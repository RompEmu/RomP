use super::{on_ui, Controller, SCREEN_CONNECT};
use crate::discover::{self, Found};
use slint::{ModelRc, VecModel};

#[derive(Default)]
pub(super) struct Finding {
    found: Vec<Found>,
    task: Option<tokio::task::AbortHandle>,
}

/// A server's name and address as listed; one found by address alone has no name of its own.
fn server_row(found: &Found) -> (String, String) {
    let address = found.url.as_str().trim_end_matches('/').to_string();
    let name = if found.by_name() {
        found.url.host_str().unwrap_or_default().to_string()
    } else {
        "RomM".to_string()
    };
    (name, address)
}

impl Controller {
    pub(super) fn find_servers(&self) {
        let Some(ui) = self.ui() else { return };
        self.stop_finding();
        ui.set_finding(true);
        self.finding.borrow_mut().found.clear();
        self.show_servers();
        let task = self.shared.rt.spawn(async move {
            let mut candidates = discover::name_candidates();
            candidates.extend(discover::network_candidates(&discover::networks(
                &discover::local_addrs(),
            )));
            discover::scan(candidates, discover::probe, discover::SCAN_TIME, |found| {
                on_ui(move |c| c.server_found(found));
            })
            .await;
            on_ui(|c| c.finding_done());
        });
        self.finding.borrow_mut().task = Some(task.abort_handle());
    }

    fn server_found(&self, found: Found) {
        discover::add(&mut self.finding.borrow_mut().found, found);
        self.show_servers();
    }

    fn finding_done(&self) {
        self.finding.borrow_mut().task = None;
        if let Some(ui) = self.ui() {
            ui.set_finding(false);
        }
    }

    pub(super) fn stop_finding(&self) {
        if let Some(task) = self.finding.borrow_mut().task.take() {
            task.abort();
        }
        if let Some(ui) = self.ui() {
            ui.set_finding(false);
        }
    }

    fn show_servers(&self) {
        let Some(ui) = self.ui() else { return };
        let rows: Vec<crate::FoundServer> = self
            .finding
            .borrow()
            .found
            .iter()
            .map(|f| {
                let (name, address) = server_row(f);
                crate::FoundServer {
                    name: name.into(),
                    address: address.into(),
                    version: f.version.clone().into(),
                }
            })
            .collect();
        ui.set_servers(ModelRc::new(VecModel::from(rows)));
    }

    pub(super) fn server_chosen(&self, index: usize) {
        let Some(ui) = self.ui() else { return };
        let url = self
            .finding
            .borrow()
            .found
            .get(index)
            .map(|f| f.url.to_string());
        let Some(url) = url else { return };
        self.stop_finding();
        ui.set_server_url(url.trim_end_matches('/').into());
        self.connect();
    }

    pub(super) fn type_address(&self) {
        self.stop_finding();
        if let Some(ui) = self.ui() {
            ui.set_screen(SCREEN_CONNECT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(url: &str) -> crate::discover::Found {
        crate::discover::Found {
            url: url.parse().unwrap(),
            version: "4.1.0".into(),
            addr: None,
        }
    }

    #[test]
    fn servers_show_their_name_and_address() {
        assert_eq!(
            server_row(&found("http://romm.local:8080/")),
            (
                "romm.local".to_string(),
                "http://romm.local:8080".to_string()
            )
        );
        assert_eq!(
            server_row(&found("http://192.168.1.5:8080/")),
            ("RomM".to_string(), "http://192.168.1.5:8080".to_string())
        );
    }
}
