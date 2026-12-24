//! Which apps an agent may ever be allowed, by the name the system lists
//! them under and the program they run as.

// Rust guideline compliant 2026-10-09

use std::fs;

use harlo_desktop_wire::AppKind;

/// What some toolkits call an app that never said its name.
const NAMELESS: &str = "unnamed";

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
    "umbriel",
    "noctalia",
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
    "guake",
    "kgx",
    "kitty",
    "konsole",
    "lxterminal",
    "mate-terminal",
    "mlterm",
    "ptyxis",
    "qterminal",
    "rio",
    "rxvt",
    "sakura",
    "st",
    "terminator",
    "terminology",
    "tilda",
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

/// The program through which a Flatpak app reaches the accessibility
/// service: the process the system names is this one, not the app's.
const FLATPAK_PROXY: &str = "xdg-dbus-proxy";

/// The program of the Flatpak app whose `.flatpak-info` says `info`: the
/// last part of its ID, such as `Ptyxis` of `org.gnome.Ptyxis`.
fn flatpak_app(info: &str) -> Option<String> {
    let id = info
        .lines()
        .skip_while(|line| line.trim() != "[Application]")
        .skip(1)
        .take_while(|line| !line.starts_with('['))
        .find_map(|line| line.strip_prefix("name="))?;
    let last = id.trim().rsplit('.').next()?;
    (!last.is_empty()).then(|| last.to_owned())
}

/// The names of the program process `pid` runs: its file's, then the one the
/// system shows for the process. Empty when the system doesn't say.
///
/// A Flatpak app goes by its own name, not by its sandbox's.
pub(crate) fn programs(pid: u32) -> Vec<String> {
    let file = fs::read_link(format!("/proc/{pid}/exe"))
        .ok()
        .and_then(|path| Some(path.file_name()?.to_string_lossy().into_owned()))
        // As Linux names a program replaced while it runs, by an update.
        .map(|file| file.trim_end_matches(" (deleted)").to_owned());
    let shown = fs::read_to_string(format!("/proc/{pid}/comm"))
        .ok()
        .map(|shown| shown.trim().to_owned());
    let programs: Vec<String> = file
        .into_iter()
        .chain(shown)
        .filter(|program| !program.is_empty())
        .collect();
    if programs.iter().any(|program| program == FLATPAK_PROXY)
        && let Ok(info) = fs::read_to_string(format!("/proc/{pid}/root/.flatpak-info"))
        && let Some(app) = flatpak_app(&info)
    {
        return vec![app];
    }
    programs
}

/// What an app is called: the `name` it gives, or its program's when it
/// gives none. `None` when neither is known.
pub(crate) fn called(name: &str, programs: &[String]) -> Option<String> {
    let given = name.trim();
    if given.is_empty() || given.eq_ignore_ascii_case(NAMELESS) {
        programs.first().cloned()
    } else {
        Some(name.to_owned())
    }
}

/// What sort of app one called `name` that runs as `programs` is, or `None`
/// when any of those is off limits. An app chooses its own name, so a
/// terminal is one whichever of them says so.
pub(crate) fn kind_of(name: &str, programs: &[String]) -> Option<AppKind> {
    programs.iter().try_fold(kind(name)?, |so_far, program| {
        Some(match kind(program)? {
            AppKind::Terminal => AppKind::Terminal,
            AppKind::Ordinary => so_far,
        })
    })
}

/// Whether an app called `name` that runs as `programs` is a terminal, off
/// limits or not: what a hidden desktop goes by, where nothing else is.
pub(crate) fn is_terminal(name: &str, programs: &[String]) -> bool {
    core::iter::once(name)
        .chain(programs.iter().map(String::as_str))
        .any(|name| TERMINALS.contains(&name.trim().to_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Programs' names as the system gives them.
    fn named(programs: &[&str]) -> Vec<String> {
        programs.iter().map(|&program| program.to_owned()).collect()
    }

    #[test]
    fn an_app_without_a_name_goes_by_its_program() {
        let ghostty = named(&["ghostty", "ghostty"]);
        for name in ["Unnamed", "unnamed", "", "  "] {
            assert_eq!(called(name, &ghostty).as_deref(), Some("ghostty"));
            assert_eq!(called(name, &[]), None, "{name:?}");
        }
        assert_eq!(
            called("python3", &named(&["python3.14"])).as_deref(),
            Some("python3")
        );
    }

    #[test]
    fn the_program_decides_whatever_the_app_calls_itself() {
        let kind = |name, programs: &[&str]| kind_of(name, &named(programs));
        assert_eq!(kind("My notes", &["ghostty"]), Some(AppKind::Terminal));
        assert_eq!(kind("kitty", &["python3.14"]), Some(AppKind::Terminal));
        assert_eq!(kind("My notes", &["noctalia"]), None);
        assert_eq!(kind("Settings", &["other", "pinentry-gtk"]), None);
        assert_eq!(kind("firefox", &["firefox"]), Some(AppKind::Ordinary));
        assert_eq!(kind("firefox", &[]), Some(AppKind::Ordinary));
    }

    #[test]
    fn a_flatpak_app_goes_by_its_own_name() {
        let info = "[Application]\nname=org.gnome.Ptyxis\nruntime=runtime/org.gnome.Platform\n\n\
                    [Instance]\nname=other\n";
        let app = flatpak_app(info).expect("named");
        assert_eq!(app, "Ptyxis");
        let named = std::slice::from_ref(&app);
        assert_eq!(kind_of("My notes", named), Some(AppKind::Terminal));
        assert_eq!(called("", named).as_deref(), Some("Ptyxis"));
        for info in [
            "",
            "[Runtime]\nname=org.gnome.Platform\n",
            "[Application]\n",
        ] {
            assert_eq!(flatpak_app(info), None, "{info:?}");
        }
    }

    #[test]
    fn this_process_has_a_program() {
        let programs = programs(std::process::id());
        assert!(
            programs
                .first()
                .is_some_and(|file| file.starts_with("harlo_desktop")),
            "{programs:?}"
        );
    }

    #[test]
    fn keeps_the_shell_and_password_prompts_out() {
        for name in [
            "gnome-shell",
            "gnome-shell-calendar-server",
            "plasmashell",
            "umbriel",
            "noctalia",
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
