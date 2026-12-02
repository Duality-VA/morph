//! The assistant table of the Settings_File.
//!
//! The table holds the panel's open state and width, its Connections and at
//! most one Active_Connection. Missing fields take the defaults (closed, 380,
//! no connections) and an unknown key is ignored, like every other settings
//! table (Requirement 30.2). The width is clamped on load and on write
//! (Requirement 30.3). No key is ever stored here (Requirement 8.2).

use engine_core::VfsPath;
use serde::{Deserialize, Serialize};
use view_host::frame::assistant::{Catalog, valid_base_url};
use view_model::assistant::{Connection, ConnectionId, ModelRow, Provider};

use crate::command::Command;
use crate::state::AppState;

/// One catalog row kept between launches.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct CachedModel {
    /// The exact model id used in a request.
    pub id: String,
    /// The context window in tokens, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<u64>,
    /// Whether the model supports reasoning output, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<bool>,
    /// A short price description, when known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Option<String>,
}

impl From<&ModelRow> for CachedModel {
    fn from(row: &ModelRow) -> Self {
        Self {
            id: row.id.clone(),
            context_window: row.context_window,
            reasoning: row.reasoning,
            price: row.price.clone(),
        }
    }
}

impl From<&CachedModel> for ModelRow {
    fn from(row: &CachedModel) -> Self {
        Self {
            id: row.id.clone(),
            context_window: row.context_window,
            reasoning: row.reasoning,
            price: row.price.clone(),
        }
    }
}

/// One `[[assistant.connections]]` row.
///
/// The URL is stored as text and validated when it is turned into a
/// [`Connection`]; an unparseable row is kept in the file but is not usable.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct ConnectionSetting {
    /// The 32-hex-digit identity the Key_Store uses.
    pub id: String,
    /// The name shown in the panel.
    pub label: String,
    /// The stable Provider spelling.
    pub provider: String,
    /// The base URL as text.
    pub base_url: String,
    /// The exact model id.
    pub model_id: String,
    /// The last catalog the provider listed, kept so a fresh window can show
    /// it while the background refresh runs.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<CachedModel>,
    /// The effort variants the selected model last advertised.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub efforts: Vec<String>,
}

impl ConnectionSetting {
    /// The setting for one Connection.
    #[must_use]
    pub fn from_connection(connection: &Connection) -> Self {
        Self {
            id: id_text(connection.id),
            label: connection.label.clone(),
            provider: connection.provider.id().to_owned(),
            base_url: connection.base_url.clone(),
            model_id: connection.model_id.clone(),
            models: Vec::new(),
            efforts: Vec::new(),
        }
    }

    /// The Connection this row describes, when every stored value is valid.
    #[must_use]
    pub fn connection(&self) -> Option<Connection> {
        let id = parse_id(&self.id)?;
        let provider = Provider::from_id(&self.provider)?;
        if !self.base_url.is_empty() && !valid_base_url(&self.base_url) {
            return None;
        }
        if self.label.trim().is_empty() || self.model_id.trim().is_empty() {
            return None;
        }
        Some(Connection {
            id,
            label: self.label.clone(),
            provider,
            base_url: self.base_url.clone(),
            model_id: self.model_id.clone(),
        })
    }
}

/// One `[[assistant.folder_grants]]` row.
///
/// The folder is stored as native path units in lowercase hexadecimal, tagged
/// with the host encoding. That preserves non-UTF-8 Linux names and unpaired
/// Windows UTF-16 units losslessly, and a row written on another host is kept
/// but unusable instead of being silently guessed (Requirements 18.2, 30.1).
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Default)]
#[serde(default)]
pub struct FolderGrantSetting {
    /// The stable Capability spelling.
    pub capability: String,
    /// The provider id the folder belongs to.
    pub provider: String,
    /// `unix_bytes` or `windows_wide`.
    pub encoding: String,
    /// The native path units, lowercase hexadecimal.
    pub path: String,
}

/// The encoding this host writes and understands.
pub const HOST_ENCODING: &str = if cfg!(windows) {
    "windows_wide"
} else {
    "unix_bytes"
};

impl FolderGrantSetting {
    /// The setting for one persisted Grant.
    #[must_use]
    pub fn from_grant(capability: view_model::assistant::Capability, folder: &VfsPath) -> Self {
        Self {
            capability: capability.id().to_owned(),
            provider: folder.provider().as_str().to_owned(),
            encoding: HOST_ENCODING.to_owned(),
            path: hex_of(folder.as_path()),
        }
    }

    /// Whether this host can use the row.
    #[must_use]
    pub fn usable(&self) -> bool {
        self.encoding == HOST_ENCODING
            && view_model::assistant::Capability::from_id(&self.capability).is_some()
    }

    /// The Grant this row describes, when this host can use it.
    #[must_use]
    pub fn grant(&self) -> Option<ai_host::Grant> {
        if !self.usable() {
            return None;
        }
        let capability = view_model::assistant::Capability::from_id(&self.capability)?;
        let path = path_of(&self.path)?;
        let folder =
            VfsPath::new(engine_core::ProviderId::new(self.provider.clone()), path).ok()?;
        Some(ai_host::Grant {
            lifetime: ai_host::GrantLifetime::Folder,
            capability,
            folder,
        })
    }
}

/// The lowercase hexadecimal native units of a path.
#[cfg(windows)]
fn hex_of(path: &std::path::Path) -> String {
    use std::os::windows::ffi::OsStrExt;
    let mut text = String::new();
    for unit in path.as_os_str().encode_wide() {
        use std::fmt::Write as _;
        let _ = write!(text, "{unit:04x}");
    }
    text
}

/// The lowercase hexadecimal native bytes of a path.
#[cfg(not(windows))]
fn hex_of(path: &std::path::Path) -> String {
    use std::os::unix::ffi::OsStrExt;
    let mut text = String::with_capacity(path.as_os_str().as_bytes().len() * 2);
    for byte in path.as_os_str().as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// The path a hexadecimal string encodes, when this host can decode it.
#[cfg(windows)]
fn path_of(hex: &str) -> Option<std::ffi::OsString> {
    use std::os::windows::ffi::OsStringExt;
    if !hex.len().is_multiple_of(4) {
        return None;
    }
    let mut units = Vec::with_capacity(hex.len() / 4);
    for index in (0..hex.len()).step_by(4) {
        units.push(u16::from_str_radix(&hex[index..index + 4], 16).ok()?);
    }
    Some(std::ffi::OsString::from_wide(&units))
}

/// The path a hexadecimal string encodes, when this host can decode it.
#[cfg(not(windows))]
fn path_of(hex: &str) -> Option<std::ffi::OsString> {
    use std::os::unix::ffi::OsStringExt;
    if !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut bytes = Vec::with_capacity(hex.len() / 2);
    for index in (0..hex.len()).step_by(2) {
        bytes.push(u8::from_str_radix(&hex[index..index + 2], 16).ok()?);
    }
    Some(std::ffi::OsString::from_vec(bytes))
}

/// The `[assistant]` table.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq)]
#[serde(default)]
pub struct AssistantSettings {
    /// Whether the panel is open.
    pub open: bool,
    /// The panel width in pixels, clamped to 300..=640.
    pub width: u16,
    /// The one Active_Connection id, when one is set.
    pub active_connection: Option<String>,
    /// The saved Connections.
    pub connections: Vec<ConnectionSetting>,
    /// The persisted Folder_Grants.
    pub folder_grants: Vec<FolderGrantSetting>,
}

impl Default for AssistantSettings {
    fn default() -> Self {
        Self {
            open: false,
            width: view_host::frame::assistant::PANEL_DEFAULT_WIDTH,
            active_connection: None,
            connections: Vec::new(),
            folder_grants: Vec::new(),
        }
    }
}

impl AssistantSettings {
    /// The smallest accepted width.
    pub const MIN: u16 = view_host::frame::assistant::PANEL_MIN_WIDTH;
    /// The largest accepted width.
    pub const MAX: u16 = view_host::frame::assistant::PANEL_MAX_WIDTH;

    /// The settings with a width every consumer accepts and at most one active
    /// id, which must name a listed Connection (Requirements 8.5, 30.3).
    #[must_use]
    pub fn sanitised(mut self) -> Self {
        self.width = self.width.clamp(Self::MIN, Self::MAX);
        self.active_connection = self
            .active_connection
            .filter(|active| self.connections.iter().any(|row| &row.id == active));
        self
    }

    /// The connections a panel may use.
    #[must_use]
    pub fn usable_connections(&self) -> Vec<Connection> {
        self.connections
            .iter()
            .filter_map(ConnectionSetting::connection)
            .collect()
    }

    /// The active id, when it names a usable Connection.
    #[must_use]
    pub fn active(&self) -> Option<ConnectionId> {
        let active = self.active_connection.as_deref()?;
        self.usable_connections()
            .into_iter()
            .find(|connection| id_text(connection.id) == active)
            .map(|connection| connection.id)
    }

    /// The table that describes the frame's panel.
    #[must_use]
    pub fn from_panel(panel: &view_host::frame::assistant::PanelState) -> Self {
        Self {
            open: panel.open,
            width: panel.stored_width.clamp(Self::MIN, Self::MAX),
            active_connection: panel.chat.active.map(id_text),
            connections: panel
                .chat
                .connections
                .iter()
                .map(|connection| {
                    let mut row = ConnectionSetting::from_connection(connection);
                    if let Some(Catalog::Loaded(models)) = panel.chat.catalogs.get(&connection.id) {
                        row.models = models.iter().map(CachedModel::from).collect();
                    }
                    if panel.chat.active == Some(connection.id) {
                        row.efforts.clone_from(&panel.efforts);
                    }
                    row
                })
                .collect(),
            folder_grants: Vec::new(),
        }
        .sanitised()
    }

    /// The panel's table with the previous Folder_Grants kept, so a panel
    /// write never drops a grant the Permissions section did not touch.
    #[must_use]
    pub fn from_panel_keeping_grants(
        panel: &view_host::frame::assistant::PanelState,
        previous: &Self,
    ) -> Self {
        let mut next = Self::from_panel(panel);
        next.folder_grants = previous.folder_grants.clone();
        next
    }
}

/// Restores the stored panel state and connections when the Settings_File is
/// read.
///
/// No network call and no Key_Store access happen here
/// (Requirements 3.8, 3.9, 6.4, 30.1).
pub fn restore(state: &mut AppState, settings: AssistantSettings) {
    let settings = settings.sanitised();
    state.frame.assistant.open = settings.open;
    state.frame.assistant.stored_width = settings.width;
    if !settings.open {
        state.frame.assistant.focus = view_host::frame::assistant::PanelFocus::Outside;
    }
    let connections = settings.usable_connections();
    let active = settings.active();
    state
        .frame
        .assistant
        .chat
        .set_connections(connections, active);
    if active.is_some() {
        if state.frame.assistant.screen == view_host::frame::assistant::PanelScreen::Empty {
            state.frame.assistant.screen = view_host::frame::assistant::PanelScreen::Chat;
        }
    } else if state.frame.assistant.screen == view_host::frame::assistant::PanelScreen::Chat {
        state.frame.assistant.screen = view_host::frame::assistant::PanelScreen::Empty;
    }
    // The stored catalog shows immediately; the refresh that follows replaces
    // it only when the provider lists something different.
    state.frame.assistant.chat.catalogs.clear();
    for row in &settings.connections {
        let Some(id) = parse_id(&row.id) else {
            continue;
        };
        if row.models.is_empty()
            || !state
                .frame
                .assistant
                .chat
                .connections
                .iter()
                .any(|connection| connection.id == id)
        {
            continue;
        }
        let models = row.models.iter().map(ModelRow::from).collect();
        state
            .frame
            .assistant
            .chat
            .catalogs
            .insert(id, Catalog::Loaded(models));
    }
    if let Some(active) = active
        && let Some(row) = settings
            .connections
            .iter()
            .find(|row| parse_id(&row.id) == Some(active))
        && !row.efforts.is_empty()
    {
        state.frame.assistant.efforts.clone_from(&row.efforts);
        let valid = state
            .frame
            .assistant
            .efforts
            .iter()
            .any(|level| level == &state.frame.assistant.effort);
        if !valid && let Some(first) = state.frame.assistant.efforts.first().cloned() {
            state.frame.assistant.effort = first;
        }
    }
}

/// Starts a background catalog refresh for every Connection while the panel is
/// on screen.
///
/// A catalog restored from Settings keeps its rows until the reply differs, and
/// a catalog already in flight is not asked for twice.
pub fn refresh_catalogs(state: &mut AppState) -> Vec<Command> {
    if !state.frame.assistant.open || !state.frame.assistant.screen.is_chat() {
        return Vec::new();
    }
    let ids: Vec<ConnectionId> = state
        .frame
        .assistant
        .chat
        .connections
        .iter()
        .map(|connection| connection.id)
        .collect();
    let mut commands = Vec::new();
    for id in ids {
        if matches!(
            state.frame.assistant.chat.catalogs.get(&id),
            Some(Catalog::Loading)
        ) {
            continue;
        }
        if !state.frame.assistant.chat.catalogs.contains_key(&id) {
            state
                .frame
                .assistant
                .chat
                .catalogs
                .insert(id, Catalog::Loading);
        }
        if let Some(connection) = state
            .frame
            .assistant
            .chat
            .connections
            .iter()
            .find(|connection| connection.id == id)
            .cloned()
        {
            commands.push(Command::AssistantListModels { connection });
        }
    }
    commands
}

/// Stores the panel's open state, width and Connections after a toggle, a drag
/// end or a connection change.
///
/// The Shell's existing settings command performs the write, so the panel adds
/// no second persistence path (Requirement 3.9, 4.3).
pub fn persist(state: &mut AppState) -> Vec<Command> {
    let previous = state.settings.assistant.clone();
    state.settings.assistant =
        AssistantSettings::from_panel_keeping_grants(&state.frame.assistant, &previous);
    crate::update::settings::store_if_changed(state)
}

/// The 32 lowercase hexadecimal digits of `id`.
#[must_use]
pub fn id_text(id: ConnectionId) -> String {
    let mut text = String::with_capacity(32);
    for byte in id.as_bytes() {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Parses 32 hexadecimal digits into an identity.
#[must_use]
pub fn parse_id(text: &str) -> Option<ConnectionId> {
    let text = text.trim();
    if text.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(ConnectionId::from_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn provider() -> impl Strategy<Value = Provider> {
        prop::sample::select(Provider::ALL.to_vec())
    }

    fn connection_setting() -> impl Strategy<Value = ConnectionSetting> {
        (
            any::<[u8; 16]>(),
            "[A-Za-z ]{1,20}",
            provider(),
            prop_oneof![
                Just(String::new()),
                Just("https://api.example.test/v1".to_owned()),
                Just("http://localhost:11434".to_owned()),
                Just("not a url".to_owned()),
            ],
            "[a-z0-9.-]{1,20}",
        )
            .prop_map(
                |(id, label, provider, base_url, model_id)| ConnectionSetting {
                    id: id_text(ConnectionId::from_bytes(id)),
                    label,
                    provider: provider.id().to_owned(),
                    base_url,
                    model_id,
                    ..ConnectionSetting::default()
                },
            )
    }

    // Feature: ai-panel, Property 8: Connection state has at most one valid active id
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn connection_state_has_at_most_one_valid_active_id(
            connections in prop::collection::vec(connection_setting(), 0..8),
            active in any::<Option<[u8; 16]>>(),
        ) {
            let active = active.map(|id| id_text(ConnectionId::from_bytes(id)));
            let settings = AssistantSettings {
                connections: connections.clone(),
                active_connection: active,
                ..AssistantSettings::default()
            }
            .sanitised();

            let listed: Vec<&str> = settings
                .connections
                .iter()
                .map(|row| row.id.as_str())
                .collect();
            if let Some(active) = &settings.active_connection {
                prop_assert!(listed.contains(&active.as_str()));
                let count = listed.iter().filter(|id| *id == active).count();
                prop_assert_eq!(count, 1);
            }

            let usable = settings.usable_connections();
            if let Some(active) = settings.active() {
                prop_assert!(usable.iter().any(|connection| connection.id == active));
            }

            // A second sanitise changes nothing.
            prop_assert_eq!(settings.clone().sanitised(), settings);
        }
    }

    #[test]
    fn an_unknown_provider_or_url_is_not_usable() {
        let row = ConnectionSetting {
            id: id_text(ConnectionId::from_bytes([1; 16])),
            label: "Work".to_owned(),
            provider: "open_ai".to_owned(),
            base_url: "ftp://example.test".to_owned(),
            model_id: "alpha".to_owned(),
            ..ConnectionSetting::default()
        };
        assert!(row.connection().is_none());

        let row = ConnectionSetting {
            provider: "not_a_provider".to_owned(),
            base_url: String::new(),
            ..row
        };
        assert!(row.connection().is_none());
    }

    #[test]
    fn an_active_id_naming_nothing_is_cleared() {
        let settings = AssistantSettings {
            active_connection: Some("missing".to_owned()),
            ..AssistantSettings::default()
        }
        .sanitised();
        assert_eq!(settings.active_connection, None);
    }
}
