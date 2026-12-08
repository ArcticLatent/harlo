//! The GStreamer inside Harlo's app bundle on macOS, in place of one the
//! system would have to bring.
//!
//! `packaging/macos/gstreamer.py` puts the plugins in the bundle's
//! `Contents/Resources/gstreamer-1.0` and the plugin scanner beside the
//! program. GStreamer looks where its environment says, so a bundled Harlo
//! sets [`Bundled::variables`] before anything starts GStreamer.

// Rust guideline compliant 2026-10-09

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// A GStreamer that came inside the app bundle.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundled {
    /// The folder of its plugins.
    plugins: PathBuf,
    /// The program that reads what each plugin has.
    scanner: PathBuf,
}

impl Bundled {
    /// The GStreamer bundled with `program`, if it runs from an app bundle
    /// that has one.
    ///
    /// A Harlo built from source has none, and plays videos with the
    /// GStreamer installed on the computer.
    #[must_use]
    pub fn beside(program: &Path) -> Option<Self> {
        let folder = program.parent()?;
        let plugins = folder.parent()?.join("Resources/gstreamer-1.0");
        plugins.is_dir().then(|| Self {
            plugins,
            scanner: folder.join("gst-plugin-scanner"),
        })
    }

    /// The environment that has GStreamer use these plugins and no others,
    /// and keep its list of them in `cache` (a file of Harlo's own, so a
    /// GStreamer installed on the computer doesn't share it).
    #[must_use]
    pub fn variables(&self, cache: &Path) -> [(&'static str, OsString); 4] {
        [
            ("GST_PLUGIN_SYSTEM_PATH_1_0", self.plugins.clone().into()),
            // (Plugins from elsewhere were built against other libraries.)
            ("GST_PLUGIN_PATH_1_0", self.plugins.clone().into()),
            ("GST_PLUGIN_SCANNER_1_0", self.scanner.clone().into()),
            (
                "GST_REGISTRY_1_0",
                cache.join("gstreamer-registry.bin").into(),
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bundle_with_plugins_points_gstreamer_at_them_and_nowhere_else() {
        let scratch = tempfile::tempdir().expect("a scratch folder");
        let contents = scratch.path().join("Harlo.app/Contents");
        let program = contents.join("MacOS/harlo");
        assert_eq!(Bundled::beside(&program), None, "no plugins, no bundle");

        let plugins = contents.join("Resources/gstreamer-1.0");
        std::fs::create_dir_all(&plugins).expect("the plugins folder");
        let bundled = Bundled::beside(&program).expect("a bundled GStreamer");
        let variables = bundled.variables(Path::new("/cache/harlo"));
        let value = |name: &str| {
            variables
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| PathBuf::from(v))
        };
        assert_eq!(value("GST_PLUGIN_SYSTEM_PATH_1_0"), Some(plugins.clone()));
        assert_eq!(value("GST_PLUGIN_PATH_1_0"), Some(plugins));
        assert_eq!(
            value("GST_PLUGIN_SCANNER_1_0"),
            Some(contents.join("MacOS/gst-plugin-scanner"))
        );
        assert_eq!(
            value("GST_REGISTRY_1_0"),
            Some(PathBuf::from("/cache/harlo/gstreamer-registry.bin"))
        );
    }
}
