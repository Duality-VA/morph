//! Embedded fonts, icons and theme files.

use std::collections::HashMap;

use iced::widget::svg;
use view_model::assistant::Provider;
use view_model::icon::IconName;
use view_model::palette::{Palette, ThemeError};

/// The regular Inter face.
pub const INTER_REGULAR: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/fonts/Inter/Inter-Regular.ttf"
));

/// The bold Inter face.
pub const INTER_BOLD: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/fonts/Inter/Inter-Bold.ttf"
));

const LIGHT_THEME: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/themes/light.toml"
));
const DARK_THEME: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/themes/dark.toml"
));

macro_rules! icon_bytes {
    ($name:literal) => {
        &include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/icons/",
            $name,
            ".svg"
        ))[..]
    };
}

macro_rules! provider_bytes {
    ($name:literal) => {
        &include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/providers/",
            $name,
            ".svg"
        ))[..]
    };
}

/// The bundled logo of one code editor, a single-colour SVG tinted by the
/// caller, keyed by the name the Settings screen shows. An editor with no
/// bundled logo (Auto, or a program the user typed) has none.
pub fn editor_logo(label: &str) -> Option<&'static [u8]> {
    macro_rules! editor_bytes {
        ($name:literal) => {
            &include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../assets/editors/",
                $name,
                ".svg"
            ))[..]
        };
    }
    Some(match label {
        "Kiro" => editor_bytes!("kiro"),
        "Zed" => editor_bytes!("zed"),
        "VS Code" => editor_bytes!("vscode"),
        "Codium" => editor_bytes!("codium"),
        "Sublime Text" => editor_bytes!("sublime"),
        _ => return None,
    })
}

/// A provider's embedded logo, a single-colour SVG tinted by the caller.
///
/// A provider with no published logo, the custom OpenAI-compatible server,
/// has none: [`provider_logo`] returns `None` and the caller draws an icon.
pub fn provider_logo(provider: Provider) -> Option<&'static [u8]> {
    Some(match provider {
        Provider::OpenAi => provider_bytes!("openai"),
        Provider::Anthropic => provider_bytes!("anthropic"),
        Provider::Gemini => provider_bytes!("gemini"),
        Provider::OpenRouter => provider_bytes!("openrouter"),
        Provider::Groq => provider_bytes!("groq"),
        Provider::DeepSeek => provider_bytes!("deepseek"),
        Provider::Mistral => provider_bytes!("mistral"),
        Provider::Xai => provider_bytes!("xai"),
        Provider::OpenCodeGo => provider_bytes!("opencode"),
        Provider::Ollama => provider_bytes!("ollama"),
        Provider::LmStudio => provider_bytes!("lmstudio"),
        Provider::CustomOpenAi => return None,
    })
}

/// Every icon's embedded SVG bytes.
pub fn icon_bytes(icon: IconName) -> &'static [u8] {
    match icon {
        IconName::Folder => icon_bytes!("folder"),
        IconName::FolderOpen => icon_bytes!("folder-open"),
        IconName::File => icon_bytes!("file"),
        IconName::Link => icon_bytes!("link"),
        IconName::Image => icon_bytes!("image"),
        IconName::Video => icon_bytes!("video"),
        IconName::Audio => icon_bytes!("audio"),
        IconName::Archive => icon_bytes!("archive"),
        IconName::Code => icon_bytes!("code"),
        IconName::Document => icon_bytes!("document"),
        IconName::Spreadsheet => icon_bytes!("spreadsheet"),
        IconName::Presentation => icon_bytes!("presentation"),
        IconName::Pdf => icon_bytes!("pdf"),
        IconName::Note => icon_bytes!("note"),
        IconName::Text => icon_bytes!("text"),
        IconName::Drive => icon_bytes!("drive"),
        IconName::Removable => icon_bytes!("removable"),
        IconName::Network => icon_bytes!("network"),
        IconName::Home => icon_bytes!("home"),
        IconName::Back => icon_bytes!("back"),
        IconName::Forward => icon_bytes!("forward"),
        IconName::Up => icon_bytes!("up"),
        IconName::Refresh => icon_bytes!("refresh"),
        IconName::NewFolder => icon_bytes!("new-folder"),
        IconName::Cut => icon_bytes!("cut"),
        IconName::Copy => icon_bytes!("copy"),
        IconName::Paste => icon_bytes!("paste"),
        IconName::Rename => icon_bytes!("rename"),
        IconName::Trash => icon_bytes!("trash"),
        IconName::Eye => icon_bytes!("eye"),
        IconName::EyeOff => icon_bytes!("eye-off"),
        IconName::Settings => icon_bytes!("settings"),
        IconName::Assistant => icon_bytes!("assistant"),
        IconName::Views => icon_bytes!("views"),
        IconName::Rows => icon_bytes!("rows"),
        IconName::Desktop => icon_bytes!("desktop"),
        IconName::Download => icon_bytes!("download"),
        IconName::Save => icon_bytes!("save"),
        IconName::Plugin => icon_bytes!("plugin"),
        IconName::Stop => icon_bytes!("stop"),
        IconName::Search => icon_bytes!("search"),
        IconName::Star => icon_bytes!("star"),
        IconName::Tag => icon_bytes!("tag"),
        IconName::Calendar => icon_bytes!("calendar"),
        IconName::ChevronDown => icon_bytes!("chevron-down"),
        IconName::ChevronRight => icon_bytes!("chevron-right"),
        IconName::ChevronLeft => icon_bytes!("chevron-left"),
        IconName::ChevronUp => icon_bytes!("chevron-up"),
        IconName::Close => icon_bytes!("close"),
        IconName::More => icon_bytes!("more"),
        IconName::Warning => icon_bytes!("warning"),
        IconName::Check => icon_bytes!("check"),
        IconName::Plus => icon_bytes!("plus"),
        IconName::History => icon_bytes!("history"),
        IconName::NewChat => icon_bytes!("new-chat"),
    }
}

/// The window-caption icons the host draws in its own title bar.
///
/// They share the icon pack's stroke style but are not [`IconName`] values:
/// that set is the public plugin vocabulary, and a plugin has no use for
/// window controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CaptionIcon {
    /// Minimise the window.
    Minimize,
    /// Maximise the window.
    Maximize,
    /// Restore a maximised window.
    Restore,
    /// Close the window.
    Close,
    /// Open a new tab.
    NewTab,
}

impl CaptionIcon {
    const ALL: [Self; 5] = [
        Self::Minimize,
        Self::Maximize,
        Self::Restore,
        Self::Close,
        Self::NewTab,
    ];

    fn bytes(self) -> &'static [u8] {
        macro_rules! caption_bytes {
            ($name:literal) => {
                &include_bytes!(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../assets/caption/",
                    $name,
                    ".svg"
                ))[..]
            };
        }
        match self {
            Self::Minimize => caption_bytes!("minimize"),
            Self::Maximize => caption_bytes!("maximize"),
            Self::Restore => caption_bytes!("restore"),
            Self::Close => caption_bytes!("close"),
            Self::NewTab => caption_bytes!("new-tab"),
        }
    }
}

/// The assets embedded in the binary.
#[derive(Debug, Clone)]
pub struct Assets {
    /// The light palette.
    pub light: Palette,
    /// The dark palette.
    pub dark: Palette,
    handles: HashMap<IconName, svg::Handle>,
    providers: HashMap<Provider, svg::Handle>,
    caption: HashMap<CaptionIcon, svg::Handle>,
}

impl Assets {
    /// Parses both bundled theme files and caches one SVG handle per icon.
    pub fn load() -> Result<Self, ThemeError> {
        let handles = IconName::ALL
            .into_iter()
            .map(|icon| (icon, svg::Handle::from_memory(icon_bytes(icon))))
            .collect();

        let providers = Provider::ALL
            .into_iter()
            .filter_map(|provider| {
                provider_logo(provider).map(|bytes| (provider, svg::Handle::from_memory(bytes)))
            })
            .collect();

        let caption = CaptionIcon::ALL
            .into_iter()
            .map(|icon| (icon, svg::Handle::from_memory(icon.bytes())))
            .collect();
        Ok(Self {
            caption,
            light: Palette::from_toml(LIGHT_THEME)?,
            dark: Palette::from_toml(DARK_THEME)?,
            handles,
            providers,
        })
    }

    /// The embedded SVG bytes for `icon`.
    pub fn icon(&self, icon: IconName) -> &'static [u8] {
        icon_bytes(icon)
    }

    /// The cached SVG handle for a title-bar caption icon.
    pub fn caption_handle(&self, icon: CaptionIcon) -> svg::Handle {
        match self.caption.get(&icon) {
            Some(handle) => handle.clone(),
            None => svg::Handle::from_memory(icon.bytes()),
        }
    }

    /// The cached SVG handle for `icon`.
    ///
    /// The handle is built once in [`Assets::load`], so rendering a plugin view
    /// with many icons clones an `Arc` instead of hashing and allocating.
    pub fn icon_handle(&self, icon: IconName) -> svg::Handle {
        match self.handles.get(&icon) {
            Some(handle) => handle.clone(),
            // `load` fills every `IconName`; this keeps the accessor total if a
            // caller builds `Assets` some other way.
            None => svg::Handle::from_memory(icon_bytes(icon)),
        }
    }

    /// The logo handle of the editor the Settings screen calls `label`.
    pub fn editor_handle(&self, label: &str) -> Option<svg::Handle> {
        editor_logo(label).map(svg::Handle::from_memory)
    }

    /// The cached logo handle of `provider`, when it has one.
    pub fn provider_handle(&self, provider: Provider) -> Option<svg::Handle> {
        self.providers.get(&provider).cloned()
    }
}
