//! Which apps an agent may ever be allowed, by the name the system lists
//! them under.

// Rust guideline compliant 2026-10-09

use crate::wire::AppKind;

/// The starts of the names of apps an agent never uses: Harlo, the
/// desktop's shell, panels, notifications and lock screens, and the
/// programs that ask for passwords and sign-ins.
const OFF_LIMITS: &[&str] = &[
    "harlo",
    // Shells, panels and notifications.
    "gnome-shell",
    "mutter",
    "plasmashell",
    "kwin",
    "kded",
    "xwayland",
    "xfce4-panel",
    "xfce4-notifyd",
    "xfdesktop",
    "mate-panel",
    "budgie-panel",
    "cinnamon",
    "lxqt-panel",
    "cosmic-panel",
    "cosmic-comp",
    "waybar",
    "swaync",
    "mako",
    "dunst",
    // Lock screens.
    "gnome-screensaver",
    "kscreenlocker",
    "xscreensaver",
    "light-locker",
    "swaylock",
    "hyprlock",
    // Passwords, keys and sign-ins.
    "polkit",
    "lxpolkit",
    "lxqt-policykit",
    "gcr-prompter",
    "gnome-keyring",
    "seahorse",
    "kwalletd",
    "ksecretd",
    "pinentry",
    "ssh-askpass",
    "ksshaskpass",
    "xdg-desktop-portal",
];

/// The names of terminals, whose user can run any command.
const TERMINALS: &[&str] = &[
    "alacritty",
    "blackbox",
    "cosmic-term",
    "foot",
    "footclient",
    "ghostty",
    "gnome-terminal",
    "gnome-terminal-server",
    "kgx",
    "kitty",
    "konsole",
    "lxterminal",
    "mate-terminal",
    "ptyxis",
    "qterminal",
    "rio",
    "terminator",
    "terminology",
    "tilix",
    "urxvt",
    "wezterm",
    "wezterm-gui",
    "xfce4-terminal",
    "xterm",
    "yakuake",
];

/// What sort of app `name` is, or `None` when it is off limits.
pub(crate) fn kind(name: &str) -> Option<AppKind> {
    let name = name.trim().to_lowercase();
    if name.is_empty() || OFF_LIMITS.iter().any(|start| name.starts_with(start)) {
        None
    } else if TERMINALS.contains(&name.as_str()) {
        Some(AppKind::Terminal)
    } else {
        Some(AppKind::Ordinary)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_shell_and_password_prompts_out() {
        for name in [
            "gnome-shell",
            "gnome-shell-calendar-server",
            "plasmashell",
            "polkit-gnome-authentication-agent-1",
            "polkit-kde-authentication-agent-1",
            "gcr-prompter",
            "pinentry-gnome3",
            "xdg-desktop-portal-gnome",
            "Harlo",
            "harlo-server",
            "",
        ] {
            assert_eq!(kind(name), None, "{name}");
        }
    }

    #[test]
    fn tells_terminals_from_other_apps() {
        assert_eq!(kind("Kitty"), Some(AppKind::Terminal));
        assert_eq!(kind("ptyxis"), Some(AppKind::Terminal));
        assert_eq!(kind("gnome-calculator"), Some(AppKind::Ordinary));
        assert_eq!(kind("python3"), Some(AppKind::Ordinary));
        assert_eq!(kind("kitty-themes"), Some(AppKind::Ordinary));
    }
}
