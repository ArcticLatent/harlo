//! How Harlo looks: a dark and a light theme, and which of them shows, as
//! chosen in Settings → Appearance.
//!
//! The choice is Harlo's alone; the server's own theme setting is left as it is.

// Rust guideline compliant 2026-10-09

use harlo_core::layout::{Appearance, ChatWidth, Speed, TextSize, TrayIcon};
use harlo_core::theme::{Contrast, DiffColors, Look, Mode, Scheme, Tokens};
use harlo_core::voice::{LANGUAGE_CODES, Model};

use super::{App, SettingChoice};

/// Each choice's values, in the order of its options.
const APPEARANCES: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];
const CONTRASTS: [Contrast; 2] = [Contrast::Standard, Contrast::More];
const DIFF_COLORS: [DiffColors; 2] = [DiffColors::GreenRed, DiffColors::BlueOrange];
const SPEEDS: [Speed; 4] = [Speed::Off, Speed::Fast, Speed::Normal, Speed::Slow];
const CHAT_WIDTHS: [ChatWidth; 4] = [
    ChatWidth::Narrow,
    ChatWidth::Normal,
    ChatWidth::Wide,
    ChatWidth::Full,
];
const TEXT_SIZES: [TextSize; 4] = [
    TextSize::Small,
    TextSize::Normal,
    TextSize::Large,
    TextSize::Larger,
];
const CODE_SIZES: [TextSize; 3] = [TextSize::Small, TextSize::Normal, TextSize::Large];
const TRAY_ICONS: [TrayIcon; 3] = [TrayIcon::Color, TrayIcon::White, TrayIcon::Black];

/// Where `value` is among `values`, or 0.
fn place<T: PartialEq>(values: &[T], value: &T) -> usize {
    values.iter().position(|v| v == value).unwrap_or_default()
}

/// Sets `slot` to option `option` of `values`; false if there's no such
/// option.
fn pick<T: Copy>(values: &[T], option: usize, slot: &mut T) -> bool {
    values.get(option).map(|&value| *slot = value).is_some()
}

impl App {
    /// The theme showing: the one chosen for the window's mode, or Harlo's
    /// own for that mode when the chosen one isn't bundled any more.
    #[must_use]
    pub fn theme(&self) -> &Scheme {
        self.theme_for(self.mode())
    }

    /// The theme chosen for `mode`; the one Harlo starts with when the
    /// chosen one is gone, or Harlo's own as the last resort.
    ///
    /// # Panics
    ///
    /// Panics if the bundled themes lack Harlo's own, which `harlo-core`'s
    /// tests check they hold.
    #[must_use]
    pub fn theme_for(&self, mode: Mode) -> &Scheme {
        use harlo_core::theme::{DEFAULT_DARK, DEFAULT_LIGHT, HARLO_DARK, HARLO_LIGHT};
        let (chosen, start, own) = match mode {
            Mode::Dark => (&self.preferences.dark_theme, DEFAULT_DARK, HARLO_DARK),
            Mode::Light => (&self.preferences.light_theme, DEFAULT_LIGHT, HARLO_LIGHT),
        };
        let pick = |id: &str| self.themes.iter().find(|t| t.id == id && t.mode == mode);
        pick(chosen)
            .or_else(|| pick(start))
            .or_else(|| pick(own))
            .expect("Harlo's own themes are bundled")
    }

    /// Whether the window is dark or light: as chosen, or the desktop's for
    /// System.
    #[must_use]
    pub fn mode(&self) -> Mode {
        match self.preferences.appearance {
            Appearance::Light => Mode::Light,
            Appearance::Dark => Mode::Dark,
            Appearance::System => self.system_mode,
        }
    }

    /// Which option of `choice` is chosen, counted from 0.
    #[must_use]
    pub fn chosen(&self, choice: SettingChoice) -> usize {
        let p = &self.preferences;
        match choice {
            SettingChoice::Appearance => place(&APPEARANCES, &p.appearance),
            SettingChoice::Contrast => place(&CONTRASTS, &p.contrast),
            SettingChoice::DiffColors => place(&DIFF_COLORS, &p.diff_colors),
            SettingChoice::Motion => place(&SPEEDS, &p.motion),
            SettingChoice::ChatWidth => place(&CHAT_WIDTHS, &p.chat_width),
            SettingChoice::TextSize => place(&TEXT_SIZES, &p.text_size),
            SettingChoice::CodeSize => place(&CODE_SIZES, &p.code_size),
            SettingChoice::TrayIcon => place(&TRAY_ICONS, &p.tray_icon),
            // After "None".
            SettingChoice::ProjectColor => self
                .sheets
                .projects
                .shown
                .as_deref()
                .and_then(|folder| self.workspace.project(folder)?.color.clone())
                .and_then(|color| {
                    harlo_core::server::PROJECT_COLORS
                        .iter()
                        .position(|c| *c == color)
                })
                .map_or(0, |i| i + 1),
            SettingChoice::ProjectSessions => usize::from(self.sheets.projects.archive),
            // The page brings its own options, with which is taken.
            SettingChoice::SignInAnswer(_)
            | SettingChoice::LocalEngine
            | SettingChoice::LocalContext => 0,
            SettingChoice::McpKind => usize::from(!self.sheets.mcp.local),
            SettingChoice::PluginTab => super::PluginTab::ALL
                .iter()
                .position(|tab| *tab == self.sheets.plugins.tab())
                .unwrap_or_default(),
            SettingChoice::VoiceModel => Model::ALL
                .iter()
                .position(|m| *m == self.voice_model())
                .unwrap_or_default(),
            SettingChoice::VoiceLanguage => LANGUAGE_CODES
                .iter()
                .position(|code| *code == p.voice_language)
                .unwrap_or_default(),
            SettingChoice::ScheduleWhen => harlo_core::schedules::When::ALL
                .iter()
                .position(|w| *w == self.sheets.schedules.draft.when)
                .unwrap_or_default(),
            SettingChoice::ScheduleDoes => harlo_core::schedules::Does::ALL
                .iter()
                .position(|d| *d == self.sheets.schedules.draft.does)
                .unwrap_or_default(),
        }
    }

    /// Takes option `option` of `choice`; false if it has no such option.
    pub(super) fn choose(&mut self, choice: SettingChoice, option: usize) -> bool {
        let p = &mut self.preferences;
        match choice {
            SettingChoice::Appearance => pick(&APPEARANCES, option, &mut p.appearance),
            SettingChoice::Contrast => pick(&CONTRASTS, option, &mut p.contrast),
            SettingChoice::DiffColors => pick(&DIFF_COLORS, option, &mut p.diff_colors),
            SettingChoice::Motion => pick(&SPEEDS, option, &mut p.motion),
            SettingChoice::ChatWidth => pick(&CHAT_WIDTHS, option, &mut p.chat_width),
            SettingChoice::TextSize => pick(&TEXT_SIZES, option, &mut p.text_size),
            SettingChoice::CodeSize => pick(&CODE_SIZES, option, &mut p.code_size),
            SettingChoice::TrayIcon => pick(&TRAY_ICONS, option, &mut p.tray_icon),
            SettingChoice::VoiceModel => Model::ALL.get(option).is_some_and(|model| {
                model.name().clone_into(&mut p.voice_model);
                true
            }),
            SettingChoice::VoiceLanguage => LANGUAGE_CODES.get(option).is_some_and(|code| {
                (*code).clone_into(&mut p.voice_language);
                true
            }),
            SettingChoice::LocalEngine => {
                let chosen = self.local.suited().nth(option).map(|e| e.id.clone());
                chosen.is_some_and(|id| {
                    self.preferences.local_engine = id;
                    true
                })
            }
            // Not Harlo's look: Settings → Projects takes them.
            SettingChoice::ProjectColor
            | SettingChoice::ProjectSessions
            | SettingChoice::ScheduleWhen
            | SettingChoice::ScheduleDoes
            | SettingChoice::SignInAnswer(_)
            | SettingChoice::McpKind
            | SettingChoice::LocalContext
            | SettingChoice::PluginTab => false,
        }
    }

    /// Adds the theme files in `folder` to the themes to choose from.
    ///
    /// A file is a family of themes that give their colours by role (see
    /// [`harlo_core::theme::semantic`]). A theme named like one already
    /// there is called "(imported)" after its name, and one whose id is
    /// already there is left out. The window takes its colours again, since
    /// the theme chosen may be one of these. Returns the files that weren't
    /// read as themes, each with why.
    pub fn import_themes(
        &mut self,
        folder: &std::path::Path,
    ) -> Vec<(std::path::PathBuf, harlo_core::theme::ThemeError)> {
        let (found, failed) = harlo_core::theme::semantic::import(folder);
        for mut theme in found {
            if self.themes.iter().any(|t| t.id == theme.id) {
                continue;
            }
            if self.themes.iter().any(|t| t.name == theme.name) {
                theme.name = format!("{} (imported)", theme.name);
            }
            self.themes.push(theme);
        }
        self.previews = std::sync::OnceLock::new();
        self.retheme();
        failed
    }

    /// The colours each of [`App::themes`] gives with the look chosen, in
    /// the list's order, for the theme cards.
    ///
    /// Resolved once, when first asked for, and again only after the
    /// contrast, the diff colours or the list of themes has changed.
    #[must_use]
    pub fn previews(&self) -> &[Tokens] {
        let look = self.theme_look();
        let (_, resolved) = self.previews.get_or_init(|| {
            let resolved = self.themes.iter().map(|t| t.tokens_with(look)).collect();
            (look, resolved)
        });
        resolved
    }

    /// The choices that change how a theme's colours are resolved.
    fn theme_look(&self) -> Look {
        Look {
            contrast: self.preferences.contrast,
            diff: self.preferences.diff_colors,
        }
    }

    /// Takes the colours from the theme showing.
    pub(super) fn retheme(&mut self) {
        let look = self.theme_look();
        if self.previews.get().is_some_and(|(with, _)| *with != look) {
            self.previews = std::sync::OnceLock::new();
        }
        self.tokens = self.theme().tokens_with(look);
    }

    /// Notes whether the desktop prefers dark, which System follows.
    pub(super) fn set_system_dark(&mut self, dark: bool) {
        self.system_mode = if dark { Mode::Dark } else { Mode::Light };
        self.retheme();
    }
}
