mod presenter;

use anyhow::Context as _;
use ash::vk;
use parking_lot::lock_api::RawMutex as _;
use parking_lot::{Mutex, RawMutex};
use romp_libretro::{HwContextProvider, RETRO_HW_CONTEXT_VULKAN};
use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::{c_char, c_uint, c_void, CStr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const RETRO_HW_RENDER_INTERFACE_VULKAN: c_uint = 0;
const RETRO_HW_RENDER_INTERFACE_VULKAN_VERSION: c_uint = 5;
const RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN: c_uint = 0;
const NEGOTIATION_VERSION: c_uint = 1;

#[repr(C)]
struct RetroVulkanImage {
    image_view: vk::ImageView,
    image_layout: vk::ImageLayout,
    create_info: vk::ImageViewCreateInfo<'static>,
}

#[repr(C)]
#[derive(Default)]
struct RetroVulkanContext {
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    queue: vk::Queue,
    queue_family_index: u32,
    presentation_queue: vk::Queue,
    presentation_queue_family_index: u32,
}

type CreateDevice = unsafe extern "C" fn(
    context: *mut RetroVulkanContext,
    instance: vk::Instance,
    gpu: vk::PhysicalDevice,
    surface: vk::SurfaceKHR,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    required_device_extensions: *const *const c_char,
    num_required_device_extensions: c_uint,
    required_device_layers: *const *const c_char,
    num_required_device_layers: c_uint,
    required_features: *const vk::PhysicalDeviceFeatures,
) -> bool;

#[repr(C)]
struct Negotiation {
    interface_type: c_uint,
    interface_version: c_uint,
    get_application_info: Option<unsafe extern "C" fn() -> *const vk::ApplicationInfo<'static>>,
    create_device: Option<CreateDevice>,
    destroy_device: Option<unsafe extern "C" fn()>,
}

#[repr(C)]
struct RenderInterface {
    interface_type: c_uint,
    interface_version: c_uint,
    handle: *mut c_void,
    instance: vk::Instance,
    gpu: vk::PhysicalDevice,
    device: vk::Device,
    get_device_proc_addr: vk::PFN_vkGetDeviceProcAddr,
    get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
    queue: vk::Queue,
    queue_index: c_uint,
    set_image:
        unsafe extern "C" fn(*mut c_void, *const RetroVulkanImage, u32, *const vk::Semaphore, u32),
    get_sync_index: unsafe extern "C" fn(*mut c_void) -> u32,
    get_sync_index_mask: unsafe extern "C" fn(*mut c_void) -> u32,
    set_command_buffers: unsafe extern "C" fn(*mut c_void, u32, *const vk::CommandBuffer),
    wait_sync_index: unsafe extern "C" fn(*mut c_void),
    lock_queue: unsafe extern "C" fn(*mut c_void),
    unlock_queue: unsafe extern "C" fn(*mut c_void),
    set_signal_semaphore: unsafe extern "C" fn(*mut c_void, vk::Semaphore),
}

#[derive(Clone, Copy)]
struct Image {
    image: vk::Image,
    layout: vk::ImageLayout,
    format: vk::Format,
}

#[derive(Default)]
struct Pending {
    image: Option<Image>,
    wait: Vec<vk::Semaphore>,
    commands: Vec<vk::CommandBuffer>,
    signal: Option<vk::Semaphore>,
}

struct Readback {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    mapped: *const u8,
    coherent: bool,
}

/// Owns the staging allocation until the fence signals and the CPU finishes reading.
struct SubmittedFrame {
    device: Arc<ash::Device>,
    fence: vk::Fence,
    readback: Readback,
    format: vk::Format,
    size: u64,
    gpu_started: Instant,
}

impl SubmittedFrame {
    fn wait(&self) -> anyhow::Result<Duration> {
        unsafe {
            self.device
                .wait_for_fences(&[self.fence], true, u64::MAX)
                .context("vkWaitForFences")?;
            self.device
                .reset_fences(&[self.fence])
                .context("vkResetFences")?;
            if !self.readback.coherent {
                let range = vk::MappedMemoryRange::default()
                    .memory(self.readback.memory)
                    .size(vk::WHOLE_SIZE);
                self.device
                    .invalidate_mapped_memory_ranges(&[range])
                    .context("vkInvalidateMappedMemoryRanges")?;
            }
        }
        Ok(self.gpu_started.elapsed())
    }

    fn pixels(&self) -> Vec<u8> {
        // SAFETY: wait completed and the owned mapping holds at least size bytes.
        let raw = unsafe { std::slice::from_raw_parts(self.readback.mapped, self.size as usize) };
        to_bgra(self.format, raw).expect("format checked before submission")
    }
}

/// Cached memory makes CPU reads fast, including DEVICE_LOCAL memory on integrated GPUs.
fn readback_memory(types: &[vk::MemoryPropertyFlags], allowed: u32) -> Option<(u32, bool)> {
    use vk::MemoryPropertyFlags as F;
    [
        F::HOST_VISIBLE | F::HOST_CACHED | F::HOST_COHERENT,
        F::HOST_VISIBLE | F::HOST_CACHED,
        F::HOST_VISIBLE | F::HOST_COHERENT,
        F::HOST_VISIBLE,
    ]
    .iter()
    .find_map(|&needs| {
        types
            .iter()
            .enumerate()
            .filter(|&(i, flags)| allowed & (1 << i) != 0 && flags.contains(needs))
            .min_by_key(|(_, flags)| flags.contains(F::DEVICE_LOCAL))
            .map(|(i, flags)| (i as u32, flags.contains(F::HOST_COHERENT)))
    })
}

/// A frame copy can fail once, as when memory runs short for a moment; this many in a row
/// means no picture is coming.
const FAILED_COPIES: u32 = 30;

const NVIDIA: u32 = 0x10de;
const APPLE: u32 = 0x106b;

/// A lost device stays lost, so there's nothing to wait for.
fn is_device_lost(error: &anyhow::Error) -> bool {
    error.downcast_ref::<vk::Result>() == Some(&vk::Result::ERROR_DEVICE_LOST)
}

/// NVIDIA and MoltenVK each pack the driver version their own way; the rest follow Vulkan's.
fn driver_version(vendor_id: u32, raw: u32) -> String {
    if vendor_id == APPLE {
        format!("{}.{}.{}", raw / 10000, raw / 100 % 100, raw % 100)
    } else if vendor_id == NVIDIA {
        format!("{}.{}.{}", raw >> 22, (raw >> 14) & 0xff, (raw >> 6) & 0xff)
    } else {
        format!(
            "{}.{}.{}",
            vk::api_version_major(raw),
            vk::api_version_minor(raw),
            vk::api_version_patch(raw)
        )
    }
}

/// Keep enumeration order for equally suitable devices, but avoid software rendering when possible.
fn preferred_gpu(devices: &[(vk::PhysicalDeviceType, bool)]) -> Option<usize> {
    devices
        .iter()
        .enumerate()
        .filter(|(_, (_, graphics))| *graphics)
        .min_by_key(|(_, (kind, _))| *kind == vk::PhysicalDeviceType::CPU)
        .map(|(i, _)| i)
}

struct DeviceState {
    device: Arc<ash::Device>,
    gpu: vk::PhysicalDevice,
    queue: vk::Queue,
    queue_family: u32,
    commands: vk::CommandBuffer,
    fence: vk::Fence,
    readback: Option<Readback>,
    last_scanout: Option<(vk::Format, u32, u32)>,
    readback_timing: Option<(Duration, Duration)>,
}

pub struct HwVulkanContext {
    presenter: RefCell<Option<presenter::Presenter>>,
    _entry: ash::Entry,
    instance: ash::Instance,
    surface: vk::SurfaceKHR,
    negotiation: RefCell<*const Negotiation>,
    state: RefCell<Option<DeviceState>>,
    interface: OnceCell<Box<RenderInterface>>,
    pending: Mutex<Pending>,
    queue_lock: RawMutex,
    failed: RefCell<Option<String>>,
    failed_copies: Cell<u32>,
}

// SAFETY: the core only reaches this from other threads through lock_queue and unlock_queue,
// which touch the raw mutex alone; everything else runs on the thread that drives the core.
unsafe impl Send for HwVulkanContext {}

pub fn library_path() -> PathBuf {
    if let Some(path) = std::env::var_os("ROMP_VULKAN_LIBRARY") {
        return path.into();
    }
    let name = if cfg!(target_os = "macos") {
        "libMoltenVK.dylib"
    } else if cfg!(windows) {
        "vulkan-1.dll"
    } else {
        "libvulkan.so.1"
    };
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(dir) = &exe_dir {
        candidates.push(dir.join("../Frameworks").join(name));
        candidates.push(dir.join(name));
    }
    if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/opt/homebrew/lib").join(name));
        candidates.push(PathBuf::from("/usr/local/lib").join(name));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .and_then(|p| p.canonicalize().ok())
        .unwrap_or_else(|| PathBuf::from(name))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Probe {
    Unavailable,
    NoSurface,
    Ready,
}

impl Probe {
    /// What the app reads back from the probe process.
    pub fn exit_code(self) -> i32 {
        match self {
            Probe::Ready => 0,
            Probe::Unavailable => 1,
            Probe::NoSurface => 2,
        }
    }
}

/// Whether a Vulkan device can be created here, and whether cores also get a surface.
pub fn probe() -> Probe {
    let ctx = HwVulkanContext::create(&library_path())
        .and_then(|ctx| ctx.create_own_device().map(|_| ctx));
    match ctx {
        Err(e) => {
            tracing::info!("no Vulkan: {e}");
            Probe::Unavailable
        }
        Ok(ctx) if ctx.surface == vk::SurfaceKHR::null() => Probe::NoSurface,
        Ok(_) => Probe::Ready,
    }
}

impl HwVulkanContext {
    fn copy_failed(&self, e: anyhow::Error) {
        let failed = self.failed_copies.get() + 1;
        self.failed_copies.set(failed);
        if failed == 1 {
            tracing::warn!("Vulkan readback: {e:#}");
        }
        if is_device_lost(&e) {
            self.log_fault();
        }
        if failed >= FAILED_COPIES || is_device_lost(&e) {
            self.fail(format!("copying the frame out: {e:#}"));
        }
    }

    pub fn create(library: &Path) -> anyhow::Result<Self> {
        // SAFETY: loading the Vulkan library runs its initializers, as any Vulkan frontend does.
        let entry = unsafe { ash::Entry::load_from(library) }
            .map_err(|e| anyhow::anyhow!("load {}: {e}", library.display()))?;
        let version = unsafe { entry.try_enumerate_instance_version() }?
            .unwrap_or(vk::API_VERSION_1_0)
            .min(vk::API_VERSION_1_3);
        let available = unsafe { entry.enumerate_instance_extension_properties(None) }?;
        let has = |name: &CStr| {
            available
                .iter()
                .any(|e| e.extension_name_as_c_str() == Ok(name))
        };
        let mut extensions = Vec::new();
        let mut flags = vk::InstanceCreateFlags::empty();
        if has(ash::khr::get_physical_device_properties2::NAME) {
            extensions.push(ash::khr::get_physical_device_properties2::NAME.as_ptr());
        }
        // Cores such as Dolphin present only through a swapchain on a surface, and there's no window.
        let headless = has(ash::khr::surface::NAME) && has(ash::ext::headless_surface::NAME);
        // NVIDIA's Windows driver offers no headless surface, so there a hidden window gives one.
        let windowed = cfg!(windows)
            && !headless
            && has(ash::khr::surface::NAME)
            && has(ash::khr::win32_surface::NAME);
        if headless || windowed {
            extensions.push(ash::khr::surface::NAME.as_ptr());
        }
        if headless {
            extensions.push(ash::ext::headless_surface::NAME.as_ptr());
        }
        if windowed {
            extensions.push(ash::khr::win32_surface::NAME.as_ptr());
        }
        if has(ash::khr::portability_enumeration::NAME) {
            extensions.push(ash::khr::portability_enumeration::NAME.as_ptr());
            flags |= vk::InstanceCreateFlags::ENUMERATE_PORTABILITY_KHR;
        }
        let app = vk::ApplicationInfo::default()
            .application_name(c"Romp")
            .engine_name(c"Romp")
            .api_version(version.max(vk::API_VERSION_1_1));
        let info = vk::InstanceCreateInfo::default()
            .application_info(&app)
            .enabled_extension_names(&extensions)
            .flags(flags);
        let instance = unsafe { entry.create_instance(&info, None) }?;
        let surface = if headless {
            let loader = ash::ext::headless_surface::Instance::new(&entry, &instance);
            let info = vk::HeadlessSurfaceCreateInfoEXT::default();
            unsafe { loader.create_headless_surface(&info, None) }.unwrap_or_default()
        } else if windowed {
            hidden_window_surface(&entry, &instance).unwrap_or_else(|e| {
                tracing::warn!("no Vulkan surface from a hidden window: {e}");
                vk::SurfaceKHR::null()
            })
        } else {
            vk::SurfaceKHR::null()
        };
        let made = match (surface == vk::SurfaceKHR::null(), headless) {
            (true, _) => "none",
            (false, true) => "headless",
            (false, false) => "hidden window",
        };
        crate::vulkan_device::stand_in(&entry, &instance);
        tracing::info!(surface = made, "Vulkan instance created");
        if surface == vk::SurfaceKHR::null() {
            tracing::warn!(
                "no Vulkan surface: cores that present through one, such as Dolphin, show no picture"
            );
        }
        Ok(Self {
            presenter: RefCell::new(None),
            _entry: entry,
            instance,
            surface,
            negotiation: RefCell::new(std::ptr::null()),
            state: RefCell::new(None),
            interface: OnceCell::new(),
            pending: Mutex::new(Pending::default()),
            queue_lock: RawMutex::INIT,
            failed: RefCell::new(None),
            failed_copies: Cell::new(0),
        })
    }

    fn create_device(&self) -> anyhow::Result<RetroVulkanContext> {
        let negotiation = *self.negotiation.borrow();
        // SAFETY: the core keeps its negotiation interface alive until it unloads.
        let create = unsafe { negotiation.as_ref() }.and_then(|n| n.create_device);
        if let Some(create) = create {
            let mut context = RetroVulkanContext::default();
            let features = vk::PhysicalDeviceFeatures::default();
            let preferred = self.preferred_physical_device()?;
            let mut attempt = |gpu| unsafe {
                create(
                    &mut context,
                    self.instance.handle(),
                    gpu,
                    self.surface,
                    crate::vulkan_device::get_instance_proc_addr,
                    std::ptr::null(),
                    0,
                    std::ptr::null(),
                    0,
                    &features,
                )
            };
            let mut created = attempt(preferred);
            if !created {
                // libretro guarantees that false leaves no devices or queues initialized.
                tracing::warn!(
                    "core rejected preferred Vulkan GPU; retrying with the core's choice"
                );
                created = attempt(vk::PhysicalDevice::null());
            }
            if !created || context.device == vk::Device::null() {
                anyhow::bail!("the core could not create its Vulkan device");
            }
            return Ok(context);
        }
        self.create_own_device()
    }

    fn preferred_physical_device(&self) -> anyhow::Result<vk::PhysicalDevice> {
        let devices = unsafe { self.instance.enumerate_physical_devices() }?;
        let capabilities: Vec<_> = devices
            .iter()
            .map(|&gpu| unsafe {
                let properties = self.instance.get_physical_device_properties(gpu);
                let graphics = self
                    .instance
                    .get_physical_device_queue_family_properties(gpu)
                    .iter()
                    .any(|f| f.queue_count > 0 && f.queue_flags.contains(vk::QueueFlags::GRAPHICS));
                (properties.device_type, graphics)
            })
            .collect();
        preferred_gpu(&capabilities)
            .map(|i| devices[i])
            .ok_or_else(|| anyhow::anyhow!("no Vulkan device with a graphics queue"))
    }

    fn create_own_device(&self) -> anyhow::Result<RetroVulkanContext> {
        let gpu = self.preferred_physical_device()?;
        let family = unsafe {
            self.instance
                .get_physical_device_queue_family_properties(gpu)
        }
        .iter()
        .position(|f| f.queue_flags.contains(vk::QueueFlags::GRAPHICS))
        .ok_or_else(|| anyhow::anyhow!("no Vulkan graphics queue"))? as u32;
        let supported = unsafe { self.instance.enumerate_device_extension_properties(gpu) }?;
        let portability = c"VK_KHR_portability_subset";
        let extensions: Vec<*const c_char> = supported
            .iter()
            .any(|e| e.extension_name_as_c_str() == Ok(portability))
            .then_some(portability.as_ptr())
            .into_iter()
            .collect();
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default()
            .queue_family_index(family)
            .queue_priorities(&priorities)];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(&extensions);
        let device = unsafe { self.instance.create_device(gpu, &info, None) }?;
        let queue = unsafe { device.get_device_queue(family, 0) };
        Ok(RetroVulkanContext {
            gpu,
            device: device.handle(),
            queue,
            queue_family_index: family,
            presentation_queue: queue,
            presentation_queue_family_index: family,
        })
    }

    fn state_for(&self, context: &RetroVulkanContext) -> anyhow::Result<DeviceState> {
        let properties = unsafe { self.instance.get_physical_device_properties(context.gpu) };
        tracing::info!(
            gpu = %unsafe { CStr::from_ptr(properties.device_name.as_ptr()) }.to_string_lossy(),
            kind = ?properties.device_type,
            vendor_id = properties.vendor_id,
            device_id = properties.device_id,
            api = %format!("{}.{}.{}", vk::api_version_major(properties.api_version),
                vk::api_version_minor(properties.api_version), vk::api_version_patch(properties.api_version)),
            driver_version = %driver_version(properties.vendor_id, properties.driver_version),
            queue_family = context.queue_family_index,
            "Vulkan device selected"
        );
        if properties.api_version >= vk::API_VERSION_1_2 {
            let mut driver = vk::PhysicalDeviceDriverProperties::default();
            let mut all = vk::PhysicalDeviceProperties2::default().push_next(&mut driver);
            unsafe {
                self.instance
                    .get_physical_device_properties2(context.gpu, &mut all);
            }
            tracing::info!(
                driver = %driver.driver_name_as_c_str().unwrap_or_default().to_string_lossy(),
                info = %driver.driver_info_as_c_str().unwrap_or_default().to_string_lossy(),
                "Vulkan driver"
            );
        }
        let device = unsafe { ash::Device::load(self.instance.fp_v1_0(), context.device) };
        let pool = unsafe {
            device.create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(context.queue_family_index)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
        }?;
        let commands = unsafe {
            device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(pool)
                    .command_buffer_count(1),
            )
        }?[0];
        let fence = unsafe { device.create_fence(&vk::FenceCreateInfo::default(), None) }?;
        Ok(DeviceState {
            device: Arc::new(device),
            gpu: context.gpu,
            queue: context.queue,
            queue_family: context.queue_family_index,
            commands,
            fence,
            readback: None,
            last_scanout: None,
            readback_timing: None,
        })
    }

    /// A lost device is asked once, as the report doesn't change.
    fn log_fault(&self) {
        if self.failed.borrow().is_some() {
            return;
        }
        let state = self.state.borrow();
        let report = state
            .as_ref()
            .and_then(|s| crate::vulkan_device::fault_report(&self.instance, &s.device));
        if let Some(report) = report {
            tracing::error!("the driver's report on the lost Vulkan device: {report}");
        }
    }

    /// Keeps the first failure, which is the one that explains the rest.
    fn fail(&self, reason: String) {
        let mut failed = self.failed.borrow_mut();
        if failed.is_none() {
            tracing::error!("Vulkan failed: {reason}");
            *failed = Some(reason);
        }
    }

    fn readback_buffer(&self, state: &mut DeviceState, size: u64) -> anyhow::Result<()> {
        if let Some(readback) = &state.readback {
            if readback.size >= size {
                return Ok(());
            }
        }
        if let Some(old) = state.readback.take() {
            unsafe {
                state.device.destroy_buffer(old.buffer, None);
                state.device.free_memory(old.memory, None);
            }
        }
        let device = &state.device;
        let buffer = unsafe {
            device.create_buffer(
                &vk::BufferCreateInfo::default()
                    .size(size)
                    .usage(vk::BufferUsageFlags::TRANSFER_DST),
                None,
            )
        }?;
        let needs = unsafe { device.get_buffer_memory_requirements(buffer) };
        let memory_types = unsafe {
            self.instance
                .get_physical_device_memory_properties(state.gpu)
        };
        let flags: Vec<_> = memory_types.memory_types[..memory_types.memory_type_count as usize]
            .iter()
            .map(|t| t.property_flags)
            .collect();
        let (type_index, coherent) = readback_memory(&flags, needs.memory_type_bits)
            .ok_or_else(|| anyhow::anyhow!("no host-visible Vulkan memory"))?;
        let memory = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(needs.size)
                    .memory_type_index(type_index),
                None,
            )
        }?;
        unsafe { device.bind_buffer_memory(buffer, memory, 0) }?;
        let mapped =
            unsafe { device.map_memory(memory, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()) }?
                .cast();
        tracing::info!(
            bytes = size,
            allocation_bytes = needs.size,
            memory_type = type_index,
            memory_flags = ?flags[type_index as usize],
            coherent,
            "Vulkan frame readback buffer allocated"
        );
        state.readback = Some(Readback {
            buffer,
            memory,
            size,
            mapped,
            coherent,
        });
        Ok(())
    }

    fn submit(&self, image: Image, width: u32, height: u32) -> anyhow::Result<SubmittedFrame> {
        let mut pending = self.pending.lock();
        let mut guard = self.state.borrow_mut();
        let state = guard
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("no Vulkan device"))?;
        let scanout = (image.format, width, height);
        if state.last_scanout != Some(scanout) {
            tracing::info!(format = ?image.format, width, height, "Vulkan scanout changed");
            state.last_scanout = Some(scanout);
        }
        let bpp = bytes_per_pixel(image.format)
            .ok_or_else(|| anyhow::anyhow!("unsupported scanout format {:?}", image.format))?;
        let size = u64::from(width) * u64::from(height) * bpp;
        self.readback_buffer(state, size)
            .context("allocating the frame readback buffer")?;
        let buffer = state.readback.as_ref().expect("readback buffer").buffer;
        let device = &state.device;
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let to_copy = vk::ImageMemoryBarrier::default()
            .image(image.image)
            .subresource_range(range)
            .old_layout(image.layout)
            .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .src_access_mask(vk::AccessFlags::MEMORY_WRITE)
            .dst_access_mask(vk::AccessFlags::TRANSFER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let back = vk::ImageMemoryBarrier::default()
            .image(image.image)
            .subresource_range(range)
            .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
            .new_layout(image.layout)
            .src_access_mask(vk::AccessFlags::TRANSFER_READ)
            .dst_access_mask(vk::AccessFlags::MEMORY_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let to_host = vk::BufferMemoryBarrier::default()
            .buffer(buffer)
            .size(vk::WHOLE_SIZE)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::HOST_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED);
        let region = vk::BufferImageCopy::default()
            .image_subresource(
                vk::ImageSubresourceLayers::default()
                    .aspect_mask(vk::ImageAspectFlags::COLOR)
                    .layer_count(1),
            )
            .image_extent(vk::Extent3D {
                width,
                height,
                depth: 1,
            });
        unsafe {
            device
                .reset_command_buffer(state.commands, vk::CommandBufferResetFlags::empty())
                .context("vkResetCommandBuffer")?;
            device
                .begin_command_buffer(
                    state.commands,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .context("vkBeginCommandBuffer")?;
            device.cmd_pipeline_barrier(
                state.commands,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[to_copy],
            );
            device.cmd_copy_image_to_buffer(
                state.commands,
                image.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                buffer,
                &[region],
            );
            device.cmd_pipeline_barrier(
                state.commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::ALL_COMMANDS | vk::PipelineStageFlags::HOST,
                vk::DependencyFlags::empty(),
                &[],
                &[to_host],
                &[back],
            );
            device
                .end_command_buffer(state.commands)
                .context("vkEndCommandBuffer")?;
        }
        let mut commands = std::mem::take(&mut pending.commands);
        commands.push(state.commands);
        let wait = std::mem::take(&mut pending.wait);
        let stages = vec![vk::PipelineStageFlags::ALL_COMMANDS; wait.len()];
        let signal: Vec<vk::Semaphore> = pending.signal.take().into_iter().collect();
        let submit = vk::SubmitInfo::default()
            .command_buffers(&commands)
            .wait_semaphores(&wait)
            .wait_dst_stage_mask(&stages)
            .signal_semaphores(&signal);
        let gpu_started = Instant::now();
        let guard = self.queue_lock.lock();
        let submitted = unsafe { device.queue_submit(state.queue, &[submit], state.fence) };
        // SAFETY: locked just above on this thread.
        unsafe { self.queue_lock.unlock(guard) };
        submitted.context("vkQueueSubmit")?;
        Ok(SubmittedFrame {
            device: state.device.clone(),
            fence: state.fence,
            readback: state.readback.take().expect("submitted buffer"),
            format: image.format,
            size,
            gpu_started,
        })
    }

    fn copy_out(&self, image: Image, width: u32, height: u32) -> anyhow::Result<Vec<u8>> {
        let frame = self.submit(image, width, height)?;
        let gpu_time = frame.wait()?;
        let cpu_started = Instant::now();
        let pixels = frame.pixels();
        let mut guard = self.state.borrow_mut();
        let state = guard.as_mut().expect("submitted device");
        state.readback = Some(frame.readback);
        state.readback_timing = Some((gpu_time, cpu_started.elapsed()));
        Ok(pixels)
    }

    fn render_interface_for(&self, state: &DeviceState) -> RenderInterface {
        RenderInterface {
            interface_type: RETRO_HW_RENDER_INTERFACE_VULKAN,
            interface_version: RETRO_HW_RENDER_INTERFACE_VULKAN_VERSION,
            handle: self as *const Self as *mut c_void,
            instance: self.instance.handle(),
            gpu: state.gpu,
            device: state.device.handle(),
            get_device_proc_addr: self.instance.fp_v1_0().get_device_proc_addr,
            get_instance_proc_addr: crate::vulkan_device::get_instance_proc_addr,
            queue: state.queue,
            queue_index: state.queue_family,
            set_image,
            get_sync_index,
            get_sync_index_mask,
            set_command_buffers,
            wait_sync_index,
            lock_queue,
            unlock_queue,
            set_signal_semaphore,
        }
    }
}

/// The window is never shown or drawn to: cores only ask the surface about formats and sizes.
/// It lasts as long as the thread that made it, which is the one driving the core.
#[cfg(windows)]
fn hidden_window_surface(
    entry: &ash::Entry,
    instance: &ash::Instance,
) -> anyhow::Result<vk::SurfaceKHR> {
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{CreateWindowExW, DestroyWindow};
    let class: Vec<u16> = "STATIC\0".encode_utf16().collect();
    let window = unsafe {
        CreateWindowExW(
            0,
            class.as_ptr(),
            std::ptr::null(),
            0,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null(),
        )
    };
    if window.is_null() {
        anyhow::bail!(
            "CreateWindowExW failed: {}",
            std::io::Error::last_os_error()
        );
    }
    let module = unsafe { GetModuleHandleW(std::ptr::null()) };
    let info = vk::Win32SurfaceCreateInfoKHR::default()
        .hinstance(module as vk::HINSTANCE)
        .hwnd(window as vk::HWND);
    let loader = ash::khr::win32_surface::Instance::new(entry, instance);
    unsafe { loader.create_win32_surface(&info, None) }.map_err(|e| {
        unsafe { DestroyWindow(window) };
        anyhow::anyhow!("vkCreateWin32SurfaceKHR: {e}")
    })
}

#[cfg(not(windows))]
fn hidden_window_surface(
    _entry: &ash::Entry,
    _instance: &ash::Instance,
) -> anyhow::Result<vk::SurfaceKHR> {
    anyhow::bail!("hidden window surfaces are Windows only")
}

fn bytes_per_pixel(format: vk::Format) -> Option<u64> {
    use vk::Format as F;
    match format {
        F::A1R5G5B5_UNORM_PACK16 | F::R5G6B5_UNORM_PACK16 => Some(2),
        F::R8G8B8A8_UNORM
        | F::R8G8B8A8_SRGB
        | F::A8B8G8R8_UNORM_PACK32
        | F::A8B8G8R8_SRGB_PACK32
        | F::B8G8R8A8_UNORM
        | F::B8G8R8A8_SRGB
        | F::A2B10G10R10_UNORM_PACK32
        | F::A2R10G10B10_UNORM_PACK32 => Some(4),
        F::R16G16B16A16_SFLOAT | F::R16G16B16A16_UNORM => Some(8),
        _ => None,
    }
}

fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 == 0 { 1.0 } else { -1.0 };
    let exp = i32::from((h >> 10) & 0x1f);
    let mant = f32::from(h & 0x3ff);
    match exp {
        0 => sign * mant * 2f32.powi(-24),
        31 => sign * f32::INFINITY,
        _ => sign * (1.0 + mant / 1024.0) * 2f32.powi(exp - 15),
    }
}

fn unit_to_byte(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// Converts the pixels a core scanned out into opaque BGRA, the layout the frame buffer carries.
fn to_bgra(format: vk::Format, raw: &[u8]) -> Option<Vec<u8>> {
    use vk::Format as F;
    let five = |v: u16| ((v << 3) | (v >> 2)) as u8;
    let ten = |v: u32| (v >> 2) as u8;
    let mut out = Vec::with_capacity(raw.len() / bytes_per_pixel(format)? as usize * 4);
    match format {
        F::R8G8B8A8_UNORM
        | F::R8G8B8A8_SRGB
        | F::A8B8G8R8_UNORM_PACK32
        | F::A8B8G8R8_SRGB_PACK32 => {
            for p in raw.as_chunks::<4>().0 {
                out.extend([p[2], p[1], p[0], 255]);
            }
        }
        F::B8G8R8A8_UNORM | F::B8G8R8A8_SRGB => {
            for p in raw.as_chunks::<4>().0 {
                out.extend([p[0], p[1], p[2], 255]);
            }
        }
        F::A1R5G5B5_UNORM_PACK16 => {
            for p in raw.as_chunks::<2>().0 {
                let v = u16::from_le_bytes(*p);
                out.extend([five(v & 31), five((v >> 5) & 31), five((v >> 10) & 31), 255]);
            }
        }
        F::R5G6B5_UNORM_PACK16 => {
            for p in raw.as_chunks::<2>().0 {
                let v = u16::from_le_bytes(*p);
                let g = (v >> 5) & 63;
                out.extend([
                    five(v & 31),
                    ((g << 2) | (g >> 4)) as u8,
                    five(v >> 11),
                    255,
                ]);
            }
        }
        F::A2B10G10R10_UNORM_PACK32 | F::A2R10G10B10_UNORM_PACK32 => {
            for p in raw.as_chunks::<4>().0 {
                let v = u32::from_le_bytes(*p);
                let (low, mid, high) =
                    (ten(v & 1023), ten((v >> 10) & 1023), ten((v >> 20) & 1023));
                if format == F::A2B10G10R10_UNORM_PACK32 {
                    out.extend([high, mid, low, 255]);
                } else {
                    out.extend([low, mid, high, 255]);
                }
            }
        }
        F::R16G16B16A16_SFLOAT | F::R16G16B16A16_UNORM => {
            for p in raw.as_chunks::<8>().0 {
                let channel = |i: usize| {
                    let v = u16::from_le_bytes([p[i * 2], p[i * 2 + 1]]);
                    if format == F::R16G16B16A16_SFLOAT {
                        unit_to_byte(half_to_f32(v))
                    } else {
                        (v >> 8) as u8
                    }
                };
                out.extend([channel(2), channel(1), channel(0), 255]);
            }
        }
        _ => return None,
    }
    Some(out)
}

/// # Safety
/// `handle` is the one handed out in the render interface, which outlives the core.
unsafe fn context<'a>(handle: *mut c_void) -> &'a HwVulkanContext {
    unsafe { &*(handle as *const HwVulkanContext) }
}

unsafe extern "C" fn set_image(
    handle: *mut c_void,
    image: *const RetroVulkanImage,
    num_semaphores: u32,
    semaphores: *const vk::Semaphore,
    _src_queue_family: u32,
) {
    let ctx = unsafe { context(handle) };
    let mut pending = ctx.pending.lock();
    pending.image = unsafe { image.as_ref() }.map(|i| Image {
        image: i.create_info.image,
        layout: i.image_layout,
        format: i.create_info.format,
    });
    pending.wait = if semaphores.is_null() {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(semaphores, num_semaphores as usize) }.to_vec()
    };
}

unsafe extern "C" fn get_sync_index(_handle: *mut c_void) -> u32 {
    0
}

unsafe extern "C" fn get_sync_index_mask(_handle: *mut c_void) -> u32 {
    1
}

unsafe extern "C" fn set_command_buffers(
    handle: *mut c_void,
    num: u32,
    commands: *const vk::CommandBuffer,
) {
    if commands.is_null() {
        return;
    }
    let ctx = unsafe { context(handle) };
    let commands = unsafe { std::slice::from_raw_parts(commands, num as usize) };
    ctx.pending.lock().commands = commands.to_vec();
}

unsafe extern "C" fn wait_sync_index(_handle: *mut c_void) {}

unsafe extern "C" fn lock_queue(handle: *mut c_void) {
    let _ = unsafe { context(handle) }.queue_lock.lock();
}

unsafe extern "C" fn unlock_queue(handle: *mut c_void) {
    // SAFETY: the core pairs every unlock with its own earlier lock_queue, and parking_lot's guard holds no state.
    unsafe { context(handle).queue_lock.unlock(Default::default()) };
}

unsafe extern "C" fn set_signal_semaphore(handle: *mut c_void, semaphore: vk::Semaphore) {
    unsafe { context(handle) }.pending.lock().signal = Some(semaphore);
}

impl HwContextProvider for HwVulkanContext {
    fn get_proc_address(&self, _sym: &str) -> *const c_void {
        std::ptr::null()
    }

    fn get_current_framebuffer(&self) -> usize {
        0
    }

    fn request_context(&self, ctx_type: u32, _major: u32, _minor: u32) -> bool {
        ctx_type == RETRO_HW_CONTEXT_VULKAN
    }

    fn make_current(&self) {}

    fn readback_bgra(&self, width: u32, height: u32) -> Vec<u8> {
        self.flush_presenter();
        if let Some(state) = self.state.borrow_mut().as_mut() {
            state.readback_timing = None;
        }
        let image = self.pending.lock().image;
        let Some(image) = image else {
            return vec![0; width as usize * height as usize * 4];
        };
        match self.copy_out(image, width, height) {
            Ok(pixels) => {
                self.failed_copies.set(0);
                pixels
            }
            Err(e) => {
                self.copy_failed(e);
                vec![0; width as usize * height as usize * 4]
            }
        }
    }

    fn failure(&self) -> Option<String> {
        self.failed.borrow().clone()
    }

    fn take_readback_timing(&self) -> Option<(Duration, Duration)> {
        self.state.borrow_mut().as_mut()?.readback_timing.take()
    }

    fn preferred_context_type(&self) -> u32 {
        RETRO_HW_CONTEXT_VULKAN
    }

    fn negotiation_version(&self, interface_type: u32) -> Option<u32> {
        (interface_type == RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN)
            .then_some(NEGOTIATION_VERSION)
    }

    unsafe fn set_negotiation_interface(&self, iface: *const c_void) -> bool {
        let negotiation = iface as *const Negotiation;
        // SAFETY: the core hands over a negotiation interface it keeps alive until it unloads.
        let Some(n) = (unsafe { negotiation.as_ref() }) else {
            return false;
        };
        if n.interface_type != RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN {
            return false;
        }
        *self.negotiation.borrow_mut() = negotiation;
        true
    }

    fn prepare(&self) -> Result<(), String> {
        if self.interface.get().is_some() {
            return Ok(());
        }
        let state = self
            .create_device()
            .and_then(|context| self.state_for(&context))
            .map_err(|e| {
                let reason = format!("{e:#}");
                self.fail(format!("creating the device: {reason}"));
                reason
            })?;
        let interface = self.render_interface_for(&state);
        *self.state.borrow_mut() = Some(state);
        let _ = self.interface.set(Box::new(interface));
        Ok(())
    }

    fn render_interface(&self) -> *const c_void {
        self.interface.get().map_or(std::ptr::null(), |i| {
            &**i as *const RenderInterface as *const c_void
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // As an AMD card with Resizable BAR lists them: VRAM, VRAM the CPU can see, then system RAM.
    const AMD_REBAR: [vk::MemoryPropertyFlags; 4] = [
        vk::MemoryPropertyFlags::DEVICE_LOCAL,
        vk::MemoryPropertyFlags::from_raw(0b0111),
        vk::MemoryPropertyFlags::from_raw(0b0110),
        vk::MemoryPropertyFlags::from_raw(0b1110),
    ];

    #[test]
    fn readback_avoids_vram_the_cpu_reads_slowly() {
        assert_eq!(readback_memory(&AMD_REBAR, !0), Some((3, true)));
    }

    #[test]
    fn readback_takes_cached_memory_that_needs_invalidating() {
        let types = [
            vk::MemoryPropertyFlags::from_raw(0b0110),
            vk::MemoryPropertyFlags::from_raw(0b1010),
        ];
        assert_eq!(readback_memory(&types, !0), Some((1, false)));
    }

    #[test]
    fn readback_falls_back_to_any_coherent_memory() {
        assert_eq!(readback_memory(&AMD_REBAR, 0b0110), Some((2, true)));
        assert_eq!(readback_memory(&AMD_REBAR, 0b0001), None);
    }

    #[test]
    fn readback_prefers_cached_integrated_gpu_memory_over_uncached_system_memory() {
        use vk::MemoryPropertyFlags as F;
        let types = [
            F::HOST_VISIBLE | F::HOST_COHERENT,
            F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_CACHED | F::HOST_COHERENT,
        ];
        assert_eq!(readback_memory(&types, !0), Some((1, true)));
        assert_eq!(readback_memory(&types, 1), Some((0, true)));
    }

    #[test]
    fn readback_prefers_system_memory_with_equivalent_cache_and_coherence() {
        use vk::MemoryPropertyFlags as F;
        for host_flags in [
            F::HOST_VISIBLE,
            F::HOST_VISIBLE | F::HOST_COHERENT,
            F::HOST_VISIBLE | F::HOST_CACHED,
            F::HOST_VISIBLE | F::HOST_CACHED | F::HOST_COHERENT,
        ] {
            let types = [host_flags | F::DEVICE_LOCAL, host_flags];
            assert_eq!(
                readback_memory(&types, !0),
                Some((1, host_flags.contains(F::HOST_COHERENT)))
            );
            assert_eq!(
                readback_memory(&types, 1),
                Some((0, host_flags.contains(F::HOST_COHERENT)))
            );
        }
    }

    #[test]
    fn readback_can_invalidate_noncoherent_integrated_gpu_memory() {
        use vk::MemoryPropertyFlags as F;
        let types = [
            F::HOST_VISIBLE | F::HOST_COHERENT,
            F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_CACHED,
        ];
        assert_eq!(readback_memory(&types, !0), Some((1, false)));
        assert_eq!(readback_memory(&[F::HOST_VISIBLE], 1), Some((0, false)));
    }

    #[test]
    fn driver_versions_read_as_the_vendor_writes_them() {
        assert_eq!(driver_version(NVIDIA, (572 << 22) | (83 << 14)), "572.83.0");
        assert_eq!(driver_version(APPLE, 10402), "1.4.2");
        assert_eq!(
            driver_version(0x1002, vk::make_api_version(0, 2, 0, 302)),
            "2.0.302"
        );
    }

    #[test]
    fn gpu_selection_prefers_hardware_with_graphics_and_keeps_ties_stable() {
        use vk::PhysicalDeviceType as T;
        assert_eq!(
            preferred_gpu(&[
                (T::CPU, true),
                (T::INTEGRATED_GPU, true),
                (T::DISCRETE_GPU, false),
                (T::DISCRETE_GPU, true),
                (T::DISCRETE_GPU, true)
            ]),
            Some(1)
        );
        for kinds in [
            [T::INTEGRATED_GPU, T::DISCRETE_GPU],
            [T::DISCRETE_GPU, T::INTEGRATED_GPU],
            [T::VIRTUAL_GPU, T::OTHER],
            [T::OTHER, T::DISCRETE_GPU],
            [T::CPU, T::CPU],
        ] {
            assert_eq!(preferred_gpu(&kinds.map(|kind| (kind, true))), Some(0));
        }
        assert_eq!(preferred_gpu(&[(T::CPU, true)]), Some(0));
        assert_eq!(preferred_gpu(&[(T::DISCRETE_GPU, false)]), None);
        assert_eq!(preferred_gpu(&[]), None);
    }

    #[test]
    fn intel_anv_uses_cached_device_local_memory_when_allowed() {
        use vk::MemoryPropertyFlags as F;
        let types = [
            F::DEVICE_LOCAL,
            F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_COHERENT,
            F::DEVICE_LOCAL | F::HOST_VISIBLE | F::HOST_COHERENT | F::HOST_CACHED,
        ];
        assert_eq!(readback_memory(&types, 0b111), Some((2, true)));
        assert_eq!(readback_memory(&types, 0b011), Some((1, true)));
        assert_eq!(readback_memory(&types, 0b001), None);
    }

    fn one(format: vk::Format, raw: &[u8]) -> [u8; 4] {
        let out = to_bgra(format, raw).expect("supported format");
        out.try_into().expect("one pixel")
    }

    #[test]
    fn every_scanout_format_becomes_bgra() {
        assert_eq!(
            one(vk::Format::R8G8B8A8_UNORM, &[10, 20, 30, 0]),
            [30, 20, 10, 255]
        );
        assert_eq!(
            one(vk::Format::B8G8R8A8_UNORM, &[30, 20, 10, 0]),
            [30, 20, 10, 255]
        );
        let orange_1555: u16 = (1 << 15) | (31 << 10) | (16 << 5);
        assert_eq!(
            one(
                vk::Format::A1R5G5B5_UNORM_PACK16,
                &orange_1555.to_le_bytes()
            ),
            [0, 132, 255, 255]
        );
        let cyan_565: u16 = (63 << 5) | 31;
        assert_eq!(
            one(vk::Format::R5G6B5_UNORM_PACK16, &cyan_565.to_le_bytes()),
            [255, 255, 0, 255]
        );
        let red_2101010: u32 = (3 << 30) | 1023;
        assert_eq!(
            one(
                vk::Format::A2B10G10R10_UNORM_PACK32,
                &red_2101010.to_le_bytes()
            ),
            [0, 0, 255, 255]
        );
        let halves: Vec<u8> = [1.0f32, 0.5, 2.0, 1.0]
            .iter()
            .flat_map(|v| f32_to_f16(*v).to_le_bytes())
            .collect();
        assert_eq!(
            one(vk::Format::R16G16B16A16_SFLOAT, &halves),
            [255, 128, 255, 255],
            "values past 1.0 are clamped"
        );
        assert_eq!(bytes_per_pixel(vk::Format::A1R5G5B5_UNORM_PACK16), Some(2));
        assert_eq!(bytes_per_pixel(vk::Format::R16G16B16A16_SFLOAT), Some(8));
        assert_eq!(bytes_per_pixel(vk::Format::BC1_RGB_UNORM_BLOCK), None);
        assert!(to_bgra(vk::Format::BC1_RGB_UNORM_BLOCK, &[0; 8]).is_none());
    }

    fn f32_to_f16(v: f32) -> u16 {
        let bits = v.to_bits();
        let sign = (bits >> 16) & 0x8000;
        let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
        let mant = (bits >> 13) & 0x3ff;
        (sign | ((exp as u32) << 10) | mant) as u16
    }

    static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn context() -> Option<(std::sync::MutexGuard<'static, ()>, Box<HwVulkanContext>)> {
        let guard = ONE_AT_A_TIME
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let ctx = HwVulkanContext::create(&library_path()).ok()?;
        Some((guard, Box::new(ctx)))
    }

    fn prepared() -> Option<(std::sync::MutexGuard<'static, ()>, Box<HwVulkanContext>)> {
        context().filter(|(_, ctx)| ctx.prepare().is_ok())
    }

    fn cleared_image(ctx: &HwVulkanContext, rgba: [f32; 4]) -> vk::Image {
        let guard = ctx.state.borrow();
        let state = guard.as_ref().unwrap();
        let device = &state.device;
        let image = unsafe {
            device.create_image(
                &vk::ImageCreateInfo::default()
                    .image_type(vk::ImageType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .extent(vk::Extent3D {
                        width: 4,
                        height: 2,
                        depth: 1,
                    })
                    .mip_levels(1)
                    .array_layers(1)
                    .samples(vk::SampleCountFlags::TYPE_1)
                    .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC),
                None,
            )
        }
        .unwrap();
        let needs = unsafe { device.get_image_memory_requirements(image) };
        let types = unsafe {
            ctx.instance
                .get_physical_device_memory_properties(state.gpu)
        };
        let index = (0..types.memory_type_count)
            .find(|&i| needs.memory_type_bits & (1 << i) != 0)
            .unwrap();
        let memory = unsafe {
            device.allocate_memory(
                &vk::MemoryAllocateInfo::default()
                    .allocation_size(needs.size)
                    .memory_type_index(index),
                None,
            )
        }
        .unwrap();
        unsafe { device.bind_image_memory(image, memory, 0) }.unwrap();
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        unsafe {
            device
                .begin_command_buffer(state.commands, &vk::CommandBufferBeginInfo::default())
                .unwrap();
            device.cmd_pipeline_barrier(
                state.commands,
                vk::PipelineStageFlags::TOP_OF_PIPE,
                vk::PipelineStageFlags::TRANSFER,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[vk::ImageMemoryBarrier::default()
                    .image(image)
                    .subresource_range(range)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)],
            );
            device.cmd_clear_color_image(
                state.commands,
                image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &vk::ClearColorValue { float32: rgba },
                &[range],
            );
            device.cmd_pipeline_barrier(
                state.commands,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::ALL_COMMANDS,
                vk::DependencyFlags::empty(),
                &[],
                &[],
                &[vk::ImageMemoryBarrier::default()
                    .image(image)
                    .subresource_range(range)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)],
            );
            device.end_command_buffer(state.commands).unwrap();
            let commands = [state.commands];
            device
                .queue_submit(
                    state.queue,
                    &[vk::SubmitInfo::default().command_buffers(&commands)],
                    state.fence,
                )
                .unwrap();
            device
                .wait_for_fences(&[state.fence], true, u64::MAX)
                .unwrap();
            device.reset_fences(&[state.fence]).unwrap();
        }
        image
    }

    /// Creates a device the way a core does, with these extensions and no features.
    fn device_as_a_core(ctx: &HwVulkanContext, extensions: &[*const c_char]) -> vk::Result {
        let lookup = crate::vulkan_device::get_instance_proc_addr;
        let found = unsafe { lookup(ctx.instance.handle(), c"vkCreateDevice".as_ptr()) };
        // SAFETY: the lookup was asked for vkCreateDevice.
        let create: vk::PFN_vkCreateDevice = unsafe { std::mem::transmute(found.unwrap()) };
        let gpu = ctx.preferred_physical_device().unwrap();
        let priorities = [1.0];
        let queues = [vk::DeviceQueueCreateInfo::default().queue_priorities(&priorities)];
        let info = vk::DeviceCreateInfo::default()
            .queue_create_infos(&queues)
            .enabled_extension_names(extensions);
        let mut device = vk::Device::null();
        let result = unsafe { create(gpu, &info, std::ptr::null(), &mut device) };
        if result == vk::Result::SUCCESS {
            let device = unsafe { ash::Device::load(ctx.instance.fp_v1_0(), device) };
            unsafe { device.destroy_device(None) };
        }
        result
    }

    #[test]
    fn a_core_creates_its_device_through_romp() {
        let Some((_guard, ctx)) = context() else {
            return;
        };
        assert_eq!(device_as_a_core(&ctx, &[]), vk::Result::SUCCESS);
    }

    #[test]
    fn a_core_that_leaves_the_depth_clamp_feature_out_still_gets_its_device() {
        let Some((_guard, ctx)) = context() else {
            return;
        };
        let gpu = ctx.preferred_physical_device().unwrap();
        let offered = unsafe { ctx.instance.enumerate_device_extension_properties(gpu) }.unwrap();
        let clamp = c"VK_EXT_depth_clamp_control";
        if !offered
            .iter()
            .any(|e| e.extension_name_as_c_str() == Ok(clamp))
        {
            return;
        }
        assert_eq!(
            device_as_a_core(&ctx, &[clamp.as_ptr()]),
            vk::Result::SUCCESS
        );
    }

    #[test]
    fn a_frame_set_by_the_core_reads_back_as_bgra() {
        let Some((_guard, ctx)) = prepared() else {
            eprintln!("no Vulkan device here, skipping");
            return;
        };
        let iface = unsafe { &*(ctx.render_interface() as *const RenderInterface) };
        assert_eq!(iface.interface_type, RETRO_HW_RENDER_INTERFACE_VULKAN);
        assert_eq!(unsafe { (iface.get_sync_index_mask)(iface.handle) }, 1);

        let image = cleared_image(&ctx, [1.0, 0.0, 0.0, 1.0]);
        let frame = RetroVulkanImage {
            image_view: vk::ImageView::null(),
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            create_info: vk::ImageViewCreateInfo::default()
                .image(image)
                .format(vk::Format::R8G8B8A8_UNORM),
        };
        unsafe { (iface.set_image)(iface.handle, &frame, 0, std::ptr::null(), 0) };
        let pixels = ctx.readback_bgra(4, 2);
        assert!(ctx.take_readback_timing().is_some());
        assert_eq!(ctx.take_readback_timing(), None);
        assert_eq!(ctx.failure(), None);
        assert_eq!(pixels.len(), 4 * 2 * 4);
        assert!(
            pixels.chunks(4).all(|p| p == [0, 0, 255, 255]),
            "{pixels:?}"
        );
    }

    #[test]
    fn async_frames_publish_in_order_and_drain_on_stop() {
        use romp_proto::frame::{FrameReader, FrameWriter};
        let Some((_guard, ctx)) = prepared() else {
            eprintln!("no Vulkan device, skipping");
            return;
        };
        let name = format!("/romp-vk-{}", std::process::id());
        let reader = FrameReader::create(&name).unwrap();
        let writer = Arc::new(Mutex::new(FrameWriter::open(&name).unwrap()));
        let red = cleared_image(&ctx, [1.0, 0.0, 0.0, 1.0]);
        let blue = cleared_image(&ctx, [0.0, 0.0, 1.0, 1.0]);
        let present = |image, width| {
            ctx.pending.lock().image = Some(Image {
                image,
                format: vk::Format::R8G8B8A8_UNORM,
                layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            });
            assert!(ctx.present(width, 2, width as f32 / 2.0));
            ctx.wait_for_image();
            assert_eq!(ctx.failure(), None);
        };
        // The core can start its next run even while the writer is occupied.
        let hold = writer.lock();
        ctx.start_presenter(writer.clone());
        present(red, 1);
        let mut pixels = Vec::new();
        assert!(reader.read_into(0, &mut pixels).is_none());
        drop(hold);

        // A paused core never submits a second frame to trigger publication.
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = loop {
            if let Some(frame) = reader.read_into(0, &mut pixels) {
                break frame;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(1));
        };
        assert_eq!((first.seq, first.width, first.aspect), (1, 1, 0.5));
        assert_eq!(pixels, [255, 0, 0, 255].repeat(2));

        // Grow both slots, then reuse one with a smaller extent.
        present(blue, 4);
        ctx.flush_presenter();
        let second = reader.read_into(first.seq, &mut pixels).unwrap();
        assert_eq!((second.seq, second.width), (2, 4));
        assert_eq!(pixels, [0, 0, 255, 255].repeat(8));
        present(red, 4);
        present(blue, 2);
        assert!(ctx.take_readback_timing().is_some());
        ctx.stop_presenter();
        let last = reader.read_into(first.seq, &mut pixels).unwrap();
        assert_eq!(
            (last.seq, last.width, last.height, last.aspect),
            (4, 2, 2, 1.0)
        );
        assert_eq!(pixels, [0, 0, 255, 255].repeat(4));
        assert!(!ctx.present(2, 2, 1.0));
        assert_eq!(ctx.readback_bgra(2, 2), [255, 0, 0, 255].repeat(4));
    }

    #[test]
    fn a_frame_that_cannot_be_copied_out_is_a_failure() {
        let Some((_guard, ctx)) = prepared() else {
            return;
        };
        let iface = unsafe { &*(ctx.render_interface() as *const RenderInterface) };
        assert_eq!(ctx.failure(), None);
        let frame = RetroVulkanImage {
            image_view: vk::ImageView::null(),
            image_layout: vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            create_info: vk::ImageViewCreateInfo::default().format(vk::Format::D32_SFLOAT),
        };
        unsafe { (iface.set_image)(iface.handle, &frame, 0, std::ptr::null(), 0) };
        for _ in 1..FAILED_COPIES {
            assert!(ctx.readback_bgra(2, 2).iter().all(|&b| b == 0));
        }
        assert_eq!(ctx.failure(), None, "a few failed copies can still recover");
        ctx.readback_bgra(2, 2);
        let first = ctx.failure().expect("a failure");
        assert!(first.contains("unsupported scanout format"), "{first}");
        ctx.readback_bgra(2, 2);
        assert_eq!(ctx.failure(), Some(first));
    }

    #[test]
    fn a_lost_device_is_told_from_other_errors_through_its_context() {
        let lost = anyhow::Error::from(vk::Result::ERROR_DEVICE_LOST).context("vkQueueSubmit");
        assert!(is_device_lost(&lost));
        let other = anyhow::Error::from(vk::Result::ERROR_OUT_OF_DEVICE_MEMORY).context("x");
        assert!(!is_device_lost(&other));
        assert!(!is_device_lost(&anyhow::anyhow!(
            "unsupported scanout format"
        )));
    }

    #[test]
    fn no_frame_reads_back_black() {
        let Some((_guard, ctx)) = prepared() else {
            return;
        };
        assert!(ctx.readback_bgra(2, 2).iter().all(|&b| b == 0));
        assert_eq!(ctx.take_readback_timing(), None);
        assert_eq!(ctx.failure(), None);
    }

    #[test]
    fn a_core_creating_its_device_is_given_a_surface() {
        use std::sync::atomic::{AtomicU64, Ordering};
        static SURFACE: AtomicU64 = AtomicU64::new(0);
        unsafe extern "C" fn create(
            _context: *mut RetroVulkanContext,
            _instance: vk::Instance,
            _gpu: vk::PhysicalDevice,
            surface: vk::SurfaceKHR,
            _get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
            _extensions: *const *const c_char,
            _num_extensions: c_uint,
            _layers: *const *const c_char,
            _num_layers: c_uint,
            _features: *const vk::PhysicalDeviceFeatures,
        ) -> bool {
            SURFACE.store(vk::Handle::as_raw(surface), Ordering::SeqCst);
            false
        }
        let Some((_guard, ctx)) = context() else {
            return;
        };
        let negotiation = Negotiation {
            interface_type: RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN,
            interface_version: NEGOTIATION_VERSION,
            get_application_info: None,
            create_device: Some(create),
            destroy_device: None,
        };
        assert!(unsafe { ctx.set_negotiation_interface(&raw const negotiation as *const c_void) });
        assert!(ctx.create_device().is_err());
        if cfg!(any(target_os = "macos", windows)) {
            // Dolphin presents only through a swapchain on this surface.
            assert_ne!(SURFACE.load(Ordering::SeqCst), 0);
        }
    }

    #[test]
    fn a_rejected_preferred_gpu_falls_back_to_the_core_choice() {
        use vk::Handle;
        static ATTEMPTS: std::sync::Mutex<Vec<bool>> = std::sync::Mutex::new(Vec::new());
        unsafe extern "C" fn create(
            context: *mut RetroVulkanContext,
            _instance: vk::Instance,
            gpu: vk::PhysicalDevice,
            _surface: vk::SurfaceKHR,
            _get_instance_proc_addr: vk::PFN_vkGetInstanceProcAddr,
            _extensions: *const *const c_char,
            _num_extensions: c_uint,
            _layers: *const *const c_char,
            _num_layers: c_uint,
            _features: *const vk::PhysicalDeviceFeatures,
        ) -> bool {
            ATTEMPTS
                .lock()
                .unwrap()
                .push(gpu == vk::PhysicalDevice::null());
            if gpu != vk::PhysicalDevice::null() {
                return false;
            }
            unsafe {
                (*context).device = vk::Device::from_raw(1);
            }
            true
        }
        let Some((_guard, ctx)) = context() else {
            return;
        };
        if ctx.preferred_physical_device().is_err() {
            return;
        }
        ATTEMPTS.lock().unwrap().clear();
        let negotiation = Negotiation {
            interface_type: RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN,
            interface_version: NEGOTIATION_VERSION,
            get_application_info: None,
            create_device: Some(create),
            destroy_device: None,
        };
        assert!(unsafe { ctx.set_negotiation_interface(&raw const negotiation as *const c_void) });
        assert!(ctx.create_device().is_ok());
        assert_eq!(*ATTEMPTS.lock().unwrap(), vec![false, true]);
    }

    #[test]
    fn only_vulkan_negotiation_is_offered() {
        let Some((_guard, ctx)) = context() else {
            return;
        };
        assert_eq!(
            ctx.negotiation_version(RETRO_HW_RENDER_CONTEXT_NEGOTIATION_INTERFACE_VULKAN),
            Some(NEGOTIATION_VERSION)
        );
        assert_eq!(ctx.negotiation_version(7), None);
        assert!(ctx.request_context(RETRO_HW_CONTEXT_VULKAN, 0, 0));
        assert!(!ctx.request_context(romp_libretro::RETRO_HW_CONTEXT_OPENGL_CORE, 3, 2));
    }
}
