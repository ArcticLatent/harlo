//! The desktop's accessibility service: whether other apps show their
//! controls to Harlo at all.
//!
//! GTK apps show theirs whenever the service runs. Apps on Qt, Chromium,
//! Electron or Firefox wait until the desktop asks for them, through the
//! service's `IsEnabled` switch, which screen readers turn on.

// Rust guideline compliant 2026-10-09

/// What the desktop's accessibility service says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// No service on the session's bus: no app shows its controls.
    Missing,
    /// The service runs, but apps that wait to be asked don't show theirs.
    Off,
    /// The service runs and asks every app to show its controls.
    On,
}

#[cfg(target_os = "linux")]
mod linux {
    use std::time::Duration;

    use super::Access;

    const NAME: &str = "org.a11y.Bus";
    const PATH: &str = "/org/a11y/bus";
    const STATUS: &str = "org.a11y.Status";
    const SWITCH: &str = "IsEnabled";

    /// A connection to the session's bus that doesn't wait long.
    async fn bus() -> zbus::Result<zbus::Connection> {
        zbus::connection::Builder::session()
            .method_timeout(Duration::from_secs(3))
            .build()
            .await
    }

    /// What the desktop's accessibility service says now.
    ///
    /// Asks over D-Bus, and waits for the answer; starts the service if the
    /// desktop starts it on demand.
    #[must_use]
    pub fn access() -> Access {
        let ask = async || -> zbus::Result<Access> {
            let bus = bus().await?;
            let launcher = zbus::Proxy::new(&bus, NAME, PATH, NAME).await?;
            if launcher.call_method("GetAddress", &()).await.is_err() {
                return Ok(Access::Missing);
            }
            let status = zbus::Proxy::new(&bus, NAME, PATH, STATUS).await?;
            Ok(if status.get_property::<bool>(SWITCH).await? {
                Access::On
            } else {
                Access::Off
            })
        };
        zbus::block_on(ask()).unwrap_or(Access::Missing)
    }

    /// Asks the desktop's accessibility service to have every app show its
    /// controls. Desktops keep this until it's turned off again.
    ///
    /// # Errors
    ///
    /// When there is no service, or it refuses.
    pub fn turn_on_access() -> Result<(), String> {
        let ask = async || -> zbus::Result<()> {
            let bus = bus().await?;
            let status = zbus::Proxy::new(&bus, NAME, PATH, STATUS).await?;
            status.set_property(SWITCH, true).await?;
            Ok(())
        };
        zbus::block_on(ask()).map_err(|error| error.to_string())
    }
}

#[cfg(target_os = "linux")]
pub use linux::{access, turn_on_access};
