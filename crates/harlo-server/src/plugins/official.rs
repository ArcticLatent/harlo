//! Harlo's official plugins: those Harlo's makers publish and keep.
//!
//! They're listed for every server from the start, with no network asked,
//! so a person sees them before adding anything. Listing one adds nothing:
//! it's added like any other plugin, from its address, and what it asks
//! for waits for a yes all the same.

// Rust guideline compliant 2026-10-09

use serde_json::{Value, json};

use crate::server::Server;

/// An official plugin as the list names it.
struct Official {
    /// The name its manifest gives it, which it's listed under once added.
    name: &'static str,
    /// What it's called where people read it.
    title: &'static str,
    /// The address it's added from.
    src: &'static str,
    /// What it's for.
    description: &'static str,
}

/// Every official plugin, in the order they're shown.
///
/// A new one goes here once its repository is public and its manifest's
/// `minHarlo` is a released Harlo; clients show the list as it comes.
const OFFICIAL: &[Official] = &[Official {
    name: "comfyui",
    title: "ComfyUI",
    src: "https://github.com/ArcticLatent/harlo-comfyui",
    description: "Make pictures, videos and sound with ComfyUI, on this computer or on Comfy \
                  Cloud: agents run workflows and templates, and a panel shows the queue, the \
                  graphics card and what was made.",
}];

impl Server {
    /// Harlo's official plugins, as clients list them, whether added or not.
    #[expect(
        clippy::unused_self,
        reason = "a server's list, beside its others; nothing of the server's is read yet"
    )]
    pub(crate) fn official_plugins(&self) -> Vec<Value> {
        OFFICIAL
            .iter()
            .map(|plugin| {
                json!({
                    "name": plugin.name,
                    "title": plugin.title,
                    "src": plugin.src,
                    "description": plugin.description,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_official_plugin_can_be_added() {
        for plugin in OFFICIAL {
            assert!(
                super::super::fetch::source(plugin.src).is_ok(),
                "{} can't be added from {}",
                plugin.name,
                plugin.src
            );
            assert!(super::super::valid_name(plugin.name), "{}", plugin.name);
        }
    }
}
