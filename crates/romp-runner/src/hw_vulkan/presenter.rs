//! One worker publishes frames in submission order, even during pause. The runner
//! reuses the core image after the fence, and the staging buffer only after publication.
use super::{HwVulkanContext, Readback, SubmittedFrame};
use anyhow::Context;
use parking_lot::Mutex;
use romp_proto::frame::{FrameWriter, SrcFormat};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

// SAFETY: the mapped allocation moves exclusively between the runner and worker.
// Neither reads it before the GPU fence signals or keeps a slice after returning it.
unsafe impl Send for Readback {}

struct Job {
    frame: SubmittedFrame,
    width: u32,
    height: u32,
    aspect: f32,
}

struct Published {
    buffer: Readback,
    timing: (Duration, Duration),
}

pub(super) struct Presenter {
    jobs: Option<mpsc::Sender<Job>>,
    ready: mpsc::Receiver<anyhow::Result<()>>,
    published: std::iter::Peekable<mpsc::IntoIter<Published>>,
    worker: Option<thread::JoinHandle<()>>,
    copying: bool,
    publishing: bool,
}

impl Presenter {
    fn new(writer: Arc<Mutex<FrameWriter>>) -> std::io::Result<Self> {
        let (jobs, work) = mpsc::channel::<Job>();
        let (ready_tx, ready) = mpsc::channel();
        let (published_tx, published) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("Vulkan readback".into())
            .spawn(move || {
                for Job {
                    frame,
                    width,
                    height,
                    aspect,
                } in work
                {
                    let gpu = match frame.wait() {
                        Ok(time) => time,
                        Err(e) => {
                            let _ = ready_tx.send(Err(e));
                            break;
                        }
                    };
                    let _ = ready_tx.send(Ok(()));
                    let start = Instant::now();
                    let pixels = frame.pixels();
                    let timing = (gpu, start.elapsed());
                    writer.lock().write(
                        &pixels,
                        width,
                        height,
                        width as usize * 4,
                        SrcFormat::Xrgb8888,
                        aspect,
                    );
                    let _ = published_tx.send(Published {
                        buffer: frame.readback,
                        timing,
                    });
                }
            })?;
        Ok(Self {
            jobs: Some(jobs),
            ready,
            published: published.into_iter().peekable(),
            worker: Some(worker),
            copying: false,
            publishing: false,
        })
    }

    fn wait_gpu(&mut self) -> anyhow::Result<()> {
        if std::mem::take(&mut self.copying) {
            self.ready.recv().context("Vulkan worker stopped")??;
        }
        Ok(())
    }

    fn collect(&mut self) -> anyhow::Result<Option<Published>> {
        if std::mem::take(&mut self.publishing) {
            return self
                .published
                .next()
                .context("Vulkan worker stopped")
                .map(Some);
        }
        Ok(None)
    }
}

impl Drop for Presenter {
    fn drop(&mut self) {
        self.jobs.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl HwVulkanContext {
    pub fn start_presenter(&self, writer: Arc<Mutex<FrameWriter>>) {
        match Presenter::new(writer) {
            Ok(worker) => {
                *self.presenter.borrow_mut() = Some(worker);
                tracing::info!("Asynchronous Vulkan readback enabled");
            }
            Err(e) => tracing::warn!("Using synchronous Vulkan readback: {e}"),
        }
    }

    /// The core has one sync index. Wait before it can reuse the image, command
    /// buffers or semaphores. Conversion can continue during the next retro_run.
    pub fn wait_for_image(&self) {
        if let Some(worker) = self.presenter.borrow_mut().as_mut() {
            if let Err(e) = worker.wait_gpu() {
                if super::is_device_lost(&e) {
                    self.log_fault();
                }
                self.fail(format!("waiting for the Vulkan frame: {e:#}"));
            }
        }
    }

    /// A software frame must not be overwritten later by an older Vulkan frame.
    /// Keep the completed buffer for the next hardware frame.
    pub fn flush_presenter(&self) {
        self.wait_for_image();
        if let Some(worker) = self.presenter.borrow_mut().as_mut() {
            if worker.publishing && worker.published.peek().is_none() {
                self.fail("Vulkan worker stopped".into());
            }
        }
    }

    /// Join before the core or Vulkan loader can go away.
    pub fn stop_presenter(&self) {
        self.flush_presenter();
        self.presenter.borrow_mut().take();
    }

    /// False asks the caller to use the synchronous path.
    pub fn present(&self, width: u32, height: u32, aspect: f32) -> bool {
        self.wait_for_image();
        let mut presenter = self.presenter.borrow_mut();
        let Some(worker) = presenter.as_mut() else {
            return false;
        };
        let image = self.pending.lock().image;
        let Some(image) = image else { return false };
        if self.failed.borrow().is_some() {
            return true;
        }
        let frame = match self.submit(image, width, height) {
            Ok(frame) => frame,
            Err(e) => {
                self.copy_failed(e);
                return true;
            }
        };
        // At most two allocations: the current GPU destination and the previous
        // CPU source. Wait for the latter only after submitting the next copy.
        match worker.collect() {
            Ok(Some(previous)) => {
                let mut guard = self.state.borrow_mut();
                let state = guard.as_mut().expect("submitted device");
                state.readback = Some(previous.buffer);
                state.readback_timing = Some(previous.timing);
            }
            Ok(None) => {}
            Err(e) => {
                let _ = frame.wait();
                self.fail(e.to_string());
                return true;
            }
        }
        let job = Job {
            frame,
            width,
            height,
            aspect,
        };
        if let Err(e) = worker.jobs.as_ref().unwrap().send(job) {
            let _ = e.0.frame.wait();
            self.fail("Vulkan worker stopped".into());
            return true;
        }
        worker.copying = true;
        worker.publishing = true;
        self.failed_copies.set(0);
        true
    }
}
