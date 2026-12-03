//! View choice, render and the template lifecycle (design "Plugin loading and
//! view choice", "Render and diagnostics").
//!
//! The shell is a thin driver over the Plugin_Host's choice logic and over the
//! `view_host` view area and template state: it stores what the host reports
//! and applies every `TemplateOutput` the template emits.

use plugin_host::location::{FailedView, RenderedView};
use plugin_host::{
    LocationEvent, SessionId as HostSessionId, ViewAddress, ViewChoice as HostChoice,
};
use view_host::frame::state::{PluginRef, ViewChoiceId};
use view_host::template::{
    TemplateMessage, TemplateMetrics, TemplateOutput, TemplateState, first_template,
};
use view_host::view_area::analysis::RenderNote;
use view_host::view_area::model::{ActiveView, ViewFailure, ViewSource};
use view_host::{HostUpdate, ViewChoice};
use view_model::action::{Action, SessionId};
use view_model::icon::IconName;
use view_model::node::ViewNode;

use plugin_host::Severity;

use crate::command::Command;
use crate::message::Msg;
use crate::state::AppState;
use crate::update::apply_host_update;
use crate::update::diagnostics;
use crate::update::tree;

/// Handles every `LocationEvent` a Location_API call or a `Response` returned.
///
/// An event the Shell has no use for is ignored.
pub fn handle_location_events(state: &mut AppState, events: Vec<LocationEvent>) -> Vec<Command> {
    let mut commands = Vec::new();
    for event in events {
        match event {
            LocationEvent::ViewChosen(choice) => commands.extend(view_chosen(state, choice)),
            LocationEvent::Rendered(view) => commands.extend(rendered(state, view)),
            LocationEvent::ViewFailed(failed) => commands.extend(view_failed(state, failed)),
            LocationEvent::Fields { entries, .. } => {
                commands.extend(crate::update::scrape::fields(state, entries));
            }
            LocationEvent::ScrapeProgress {
                instance, progress, ..
            } => {
                commands.extend(crate::update::scrape::progress(state, instance, progress));
            }
            LocationEvent::SelectionChanged { ids, .. } => {
                commands.extend(crate::update::selection::adopted(state, ids));
            }
            LocationEvent::OpenRequested { id, .. } => {
                commands.extend(crate::update::opener::requested(state, &id));
            }
            LocationEvent::OpenUriRequested { plugin, uri, .. } => {
                commands.extend(crate::update::opener::uri_event(state, &plugin, &uri));
            }
            LocationEvent::OpenWithRequested {
                plugin, id, role, ..
            } => {
                commands.extend(crate::update::opener::open_with_event(
                    state, &plugin, &id, role,
                ));
            }
            LocationEvent::PluginAdded { plugin, result, .. } => {
                commands.extend(finish_save(state, plugin.as_str(), result.is_ok()));
            }
            LocationEvent::DraftLoaded {
                plugin,
                result,
                diagnostics,
            } => {
                commands.extend(crate::assistant::update::draft_loaded(
                    state,
                    plugin.as_str(),
                    &result,
                    &diagnostics,
                ));
                commands.extend(crate::assistant::project::open_draft_permission_cards(
                    state,
                ));
            }
            LocationEvent::PreviewDone { ticket, outcome } => {
                commands.extend(crate::assistant::update::preview_done(
                    state, ticket, outcome,
                ));
            }
            _ => {}
        }
    }
    if let Some(address) = state.pending_view_restore.take() {
        commands.extend(choose_address(state, &address));
    }
    commands.extend(diagnostics::refresh(state));
    commands
}

/// Records the view the host chose and sends the switcher's rows
/// (Requirements 10.5, 11.1, 11.5).
fn view_chosen(state: &mut AppState, choice: HostChoice) -> Vec<Command> {
    state.active_view = choice.active.clone();
    state.offered = choice.offered.clone();

    // The host picked its best view; if this folder (or an ancestor) has a
    // remembered one, switch after this event batch, not before the offered
    // list exists and not inside the batch where later renders could win.
    if let Some(path) = state.location.as_ref()
        && let Some(saved) = saved_view(state, path)
        && let Some(address) = state
            .offered
            .iter()
            .find(|offered| offered.address.as_str() == saved)
            .map(|offered| offered.address.clone())
        && state.active_view.as_ref() != Some(&address)
    {
        state.pending_view_restore = Some(address);
    }

    if state.offered.is_empty() {
        state.view_area.set_view(ActiveView::NoViews {
            plugin_dir: Some(state.config_dir.user_plugins.display().to_string()),
        });
    }

    let choices = choice_rows(state, state.active_view.as_ref());
    apply_host_update(state, HostUpdate::Views(choices))
}

/// Switches to the offered view whose address text equals `id`
/// (Requirement 11.2).
pub fn switch_view(state: &mut AppState, id: &ViewChoiceId) -> Vec<Command> {
    let Some(address) = state
        .offered
        .iter()
        .find(|offered| offered.address.as_str() == id.as_str())
        .map(|offered| offered.address.clone())
    else {
        return Vec::new();
    };
    let mut commands = choose_address(state, &address);
    // A view the person chose is remembered for this folder, so it survives a
    // restart and applies to its subfolders until they choose their own.
    if state.active_view.as_ref() == Some(&address) {
        if let Some(path) = state.location.as_ref() {
            state
                .settings
                .folder_views
                .insert(format!("{path}"), address.as_str().to_owned());
        }
        commands.extend(crate::update::settings::store_if_changed(state));
    }
    commands
}

/// Applies the view remembered for the open folder (or its nearest ancestor
/// with one) once the host has offered its views.
pub fn restore_for_location(state: &mut AppState) -> Vec<Command> {
    let Some(path) = state.location.clone() else {
        return Vec::new();
    };
    let Some(saved) = saved_view(state, &path) else {
        return Vec::new();
    };
    let Some(address) = state
        .offered
        .iter()
        .find(|offered| offered.address.as_str() == saved)
        .map(|offered| offered.address.clone())
    else {
        return Vec::new();
    };
    if state.active_view.as_ref() == Some(&address) {
        return Vec::new();
    }
    choose_address(state, &address)
}

/// The nearest remembered view for `path`, walking up to the root.
fn saved_view(state: &AppState, path: &engine_core::VfsPath) -> Option<String> {
    let mut current = Some(path.clone());
    while let Some(path) = current {
        if let Some(view) = state.settings.folder_views.get(&format!("{path}")) {
            return Some(view.clone());
        }
        current = path.parent();
    }
    None
}

/// Activates `address` on the host and re-sends the switcher's rows with it
/// active (Requirement 11.2).
///
/// `choose_view` emits no `ViewChosen`, so the switcher would otherwise keep
/// the previous view checked.
pub(crate) fn choose_address(state: &mut AppState, address: &ViewAddress) -> Vec<Command> {
    // The switcher's active row is clickable, so re-choosing the view on screen
    // is reachable. The host answers that with no events; tearing the template
    // down here would leave the pane with nothing to render, because no
    // `Rendered` follows to build a new one.
    let was_active = state.active_view.as_ref() == Some(address);

    let events = match state.plugin.as_mut() {
        Some(plugin) => match plugin.choose_view(address) {
            Ok(events) => events,
            // A view that is no longer offered changes nothing.
            Err(_) => return Vec::new(),
        },
        None => return Vec::new(),
    };

    if events.is_empty() {
        let missing = state.template.is_none();
        if was_active && !missing {
            return Vec::new();
        }
        if missing {
            // The host is already on this view, so choosing it again does
            // nothing; start a fresh instance so a Template_State comes back.
            state.active_view = Some(address.clone());
            state.active_instance = None;
            discard_template(state);
            state.view_area.set_view(ActiveView::Ready);
            let mut commands = crate::update::scrape::clear(state);
            let restarted = state
                .plugin
                .as_mut()
                .map(plugin_host::Runtime::restart_active_view)
                .unwrap_or_default();
            commands.extend(handle_location_events(state, restarted));
            commands.extend(send_views(state));
            return commands;
        }
        // The host already has this view and the template belongs to it. Only
        // the switcher's check needs syncing.
        state.active_view = Some(address.clone());
        return send_views(state);
    }

    state.active_view = Some(address.clone());
    state.active_instance = None;
    discard_template(state);
    state.view_area.set_view(ActiveView::Ready);

    // The status bar's scrape indicator belonged to the view that just went
    // away (Requirement 21.3).
    let mut commands = crate::update::scrape::clear(state);
    commands.extend(handle_location_events(state, events));
    commands.extend(send_views(state));
    commands
}

/// Ends the draft of a plugin that was just saved, once the saved plugin has
/// loaded, and shows the view the user was on again.
fn finish_save(state: &mut AppState, plugin: &str, loaded: bool) -> Vec<Command> {
    let Some(finishing) = state
        .assistant
        .project
        .finishing_save
        .take_if(|f| f.plugin == plugin)
    else {
        return Vec::new();
    };
    if !loaded {
        // The saved plugin did not load: keep the draft the user can still see.
        return Vec::new();
    }
    let Some(id) = plugin_host::manifest::PluginId::parse(plugin) else {
        return Vec::new();
    };
    let Some(runtime) = state.plugin.as_mut() else {
        return Vec::new();
    };
    let mut events = runtime.finish_draft(&id).unwrap_or_default();
    if let Some(view) = finishing.view
        && let Ok(chosen) = runtime.choose_view(&view)
    {
        events.extend(chosen);
    }
    let mut commands = handle_location_events(state, events);
    commands.extend(send_views(state));
    commands
}

/// Re-sends the switcher's rows from the offered list the host reports
/// (Requirement 11.2).
pub(crate) fn send_views(state: &mut AppState) -> Vec<Command> {
    let offered = state
        .plugin
        .as_ref()
        .and_then(|plugin| plugin.offered_views().ok())
        .unwrap_or_default();
    state.offered = offered;
    if state.offered.is_empty() {
        state.view_area.set_view(ActiveView::NoViews {
            plugin_dir: Some(state.config_dir.user_plugins.display().to_string()),
        });
    }
    let choices = choice_rows(state, state.active_view.as_ref());
    apply_host_update(state, HostUpdate::Views(choices))
}

/// One switcher row per offered view, in the host's order (Requirement 10.5).
fn choice_rows(state: &AppState, active: Option<&ViewAddress>) -> Vec<ViewChoice> {
    let views = state
        .plugin
        .as_ref()
        .map(plugin_host::Runtime::views)
        .unwrap_or_default();
    let plugins = state
        .plugin
        .as_ref()
        .map(plugin_host::Runtime::plugins)
        .unwrap_or_default();

    state
        .offered
        .iter()
        .map(|offered| {
            let info = views.iter().find(|info| info.address == offered.address);
            let plugin = offered.address.plugin().as_str().to_owned();
            let owner = plugins.iter().find(|owner| owner.id.as_str() == plugin);
            ViewChoice {
                id: ViewChoiceId::new(offered.address.as_str()),
                plugin,
                plugin_name: owner
                    .map_or_else(|| offered.address.plugin().as_str().to_owned(), |owner| {
                        owner.manifest.name().to_owned()
                    }),
                plugin_description: owner
                    .and_then(|owner| owner.manifest.description().map(str::to_owned)),
                title: info.map_or_else(
                    || offered.address.as_str().to_owned(),
                    |info| info.title.clone(),
                ),
                icon: info.map_or_else(
                    || view_model::icon::ViewIcon::Host(IconName::Folder),
                    |info| info.icon.clone(),
                ),
                active: active == Some(&offered.address),
                draft: info.is_some_and(|info| info.draft),
            }
        })
        .collect()
}

/// Displays one rendered Definition and keeps the template state
/// (Requirements 12.1, 11.6, 11.7).
fn rendered(state: &mut AppState, view: RenderedView) -> Vec<Command> {
    let same_instance = state.active_instance.map(|(instance, _)| instance) == Some(view.instance);
    state.active_instance = Some((view.instance, view.render_id));

    let source = view_source(state, &view.address);
    let template_commands = template_definition(state, same_instance, &view.node);
    let applied = state.view_area.set_definition(view.node, source);
    state.view_area.set_view(ActiveView::Ready);

    for note in &applied.notes {
        file_note(state, note);
    }

    let mut commands = template_commands;
    if !applied.restore.is_empty() {
        commands.push(Command::RunRestore(applied.restore));
    }
    commands
}

/// Shows the failure card for one failed view instance (Requirement 12.4).
fn view_failed(state: &mut AppState, failed: FailedView) -> Vec<Command> {
    let source = view_source(state, &failed.address);
    state.view_area.set_view(ActiveView::Failed(ViewFailure {
        plugin: source.plugin,
        plugin_name: source.plugin_name,
        view_title: source.view_title,
        reason: failed.reason,
    }));
    Vec::new()
}

/// The plugin and view identity a Definition came from.
fn view_source(state: &AppState, address: &ViewAddress) -> ViewSource {
    let views = state
        .plugin
        .as_ref()
        .map(plugin_host::Runtime::views)
        .unwrap_or_default();
    let title = views
        .iter()
        .find(|info| &info.address == address)
        .map_or_else(
            || address.view().as_str().to_owned(),
            |info| info.title.clone(),
        );
    let plugin_name = state
        .plugin
        .as_ref()
        .and_then(|plugin| {
            plugin
                .plugins()
                .into_iter()
                .find(|info| &info.id == address.plugin())
                .map(|info| info.manifest.name().to_owned())
        })
        .unwrap_or_else(|| address.plugin().as_str().to_owned());

    ViewSource {
        plugin: PluginRef::new(address.plugin().as_str()),
        plugin_name,
        view_title: title,
    }
}

/// The view title the host registered for `address`, for the scrape status.
pub(crate) fn view_title(state: &AppState, address: &ViewAddress) -> String {
    state
        .plugin
        .as_ref()
        .map(plugin_host::Runtime::views)
        .unwrap_or_default()
        .into_iter()
        .find(|info| &info.address == address)
        .map_or_else(String::new, |info| info.title)
}

/// Creates or keeps the Template_State for one Definition (Requirements 11.6,
/// 11.7).
fn template_definition(
    state: &mut AppState,
    same_instance: bool,
    definition: &ViewNode,
) -> Vec<Command> {
    let Some(mut config) = first_template(definition) else {
        return Vec::new();
    };
    let icons = view_host::template::template_icons(definition).to_vec();
    state.store.set_icons(&icons);
    config.now_ms = crate::command::now_millis();
    config.scraping = state.frame.scrape.is_some();
    let mut metrics = TemplateMetrics::for_config(state.frame.settings.density, &config);
    metrics.font_scale = u16::from(state.frame.settings.font_scale.percent());

    let mut commands = if same_instance && state.template.is_some() {
        let outputs = {
            let Some(template) = state.template.as_mut() else {
                return Vec::new();
            };
            template.keep(&config, &state.store, &state.selection, metrics)
        };
        apply_template_outputs(state, outputs)
    } else {
        discard_template(state);
        let (template, notes) = TemplateState::create(&config, &state.store, metrics);
        state.template = Some(template);
        for note in notes {
            file_note(state, &note);
        }
        Vec::new()
    };
    // Column widths the person dragged are stored with the settings; apply
    // them to the fresh or kept template.
    if let Some(template) = state.template.as_mut() {
        template.set_column_widths(state.settings.column_widths.clone());
        template.set_icons(icons);
    }
    // A template that starts or stops reading `child_count` (a view switch, a
    // draft reload, a Save) must start or stop the counting. Counting is
    // otherwise decided only when the store is rebuilt, so a view that asked
    // for folder counts stayed blank until the user navigated.
    let wanted = state
        .template
        .as_ref()
        .is_some_and(TemplateState::reads_child_count);
    if wanted != state.child_counts.is_wanted() {
        commands.extend(crate::update::folder::refresh_current(state));
    }
    // The same for a view that starts or stops showing folder sizes.
    let sizes_wanted = state
        .template
        .as_ref()
        .is_some_and(TemplateState::reads_folder_size);
    if sizes_wanted != state.folder_sizes.is_wanted() {
        commands.extend(crate::update::folder::refresh_current(state));
    }
    commands
}

/// Applies one message from the active template (Requirement 11.8).
pub fn template_message(state: &mut AppState, message: TemplateMessage) -> Vec<Command> {
    if let TemplateMessage::RowButton { column, entry } = message {
        return row_button(state, column, &entry);
    }
    let captures_input = state.frame.captures_input();
    let resized = matches!(message, TemplateMessage::ColumnResizeEnded);
    let outputs = {
        let Some(template) = state.template.as_mut() else {
            return Vec::new();
        };
        template.update(message, &state.store, &state.selection, captures_input)
    };
    let mut commands = apply_template_outputs(state, outputs);
    if resized {
        if let Some(template) = state.template.as_ref() {
            state.settings.column_widths = template.column_widths_override().clone();
        }
        commands.extend(crate::update::settings::store_if_changed(state));
    }
    commands.extend(crate::thumbs::refresh(state));
    commands
}

/// Answers one Row_Button_Column press (Requirements 49.10 and 49.11).
///
/// The action comes from the Definition's column and the pressed row's entry,
/// never from the message, and then travels the same delivery checks as any
/// pressed action.
fn row_button(state: &mut AppState, column: usize, entry: &SessionId) -> Vec<Command> {
    let Some((instance, render_id)) = state.active_instance else {
        return Vec::new();
    };
    let host: HostSessionId = entry.clone().into();
    let Some(action) = state
        .plugin
        .as_ref()
        .and_then(|runtime| runtime.row_button_action(instance, render_id, column, &host))
    else {
        return Vec::new();
    };
    deliver(state, action.to_action())
}

/// Rebuilds the template after an Entry_Store change (Requirement 11.8).
pub(crate) fn refresh_template(state: &mut AppState) -> Vec<Command> {
    let outputs = {
        let Some(template) = state.template.as_mut() else {
            return Vec::new();
        };
        template.refresh(&state.store, &state.selection)
    };
    apply_template_outputs(state, outputs)
}

/// Tells the open template that a folder stays expanded, by its new id
/// (Requirement 13.6).
pub(crate) fn toggle_expanded(state: &mut AppState, id: &HostSessionId) -> Vec<Command> {
    template_message(
        state,
        TemplateMessage::ChevronToggled(SessionId::from(id.clone())),
    )
}

/// Ends the Template_State, its expanded folders and their stored children
/// (Requirements 11.9, 13.7).
pub(crate) fn discard_template(state: &mut AppState) {
    if let Some(template) = state.template.take() {
        template.discard();
    }
    // The host owns the entry model, so its expanded folders have to go too:
    // dropping only the Shell's copy would leave `Runtime::entries()` reporting
    // children of folders that are no longer expanded, and the next rebuild
    // would put them straight back into the store (Requirement 13.7).
    let expanded: Vec<HostSessionId> = std::mem::take(&mut state.expanded).into_iter().collect();
    if !expanded.is_empty()
        && let Some(plugin) = state.plugin.as_mut()
    {
        for folder in &expanded {
            // An ended Location_Session has no folders left to collapse, and
            // the store is dropped below either way.
            let _ = plugin.collapse(folder);
        }
    }
    for folder in expanded {
        state.store.drop_children(&SessionId::from(folder));
    }
}

/// Applies every `TemplateOutput` a template returned.
fn apply_template_outputs(state: &mut AppState, outputs: Vec<TemplateOutput>) -> Vec<Command> {
    let mut commands = Vec::new();
    for output in outputs {
        match output {
            TemplateOutput::Frame(message) => {
                commands.extend(crate::update::update(state, Msg::Frame(message)));
            }
            TemplateOutput::Note(note) => {
                commands.extend(file_note(state, &note));
            }
            TemplateOutput::Action(action) => commands.extend(deliver(state, action)),
            TemplateOutput::Selection(selection) => {
                commands.extend(crate::update::selection::proposed(state, &selection));
            }
            TemplateOutput::Expand(id) => {
                commands.extend(tree::expand(state, HostSessionId::from(id)));
            }
            TemplateOutput::Collapse(id) => {
                commands.extend(tree::collapse(state, HostSessionId::from(id)));
            }
        }
    }
    commands
}

/// Delivers one action from the view on screen (Requirements 12.2, 12.10,
/// 12.11).
pub fn deliver(state: &mut AppState, action: Action) -> Vec<Command> {
    let Some((instance, render_id)) = state.active_instance else {
        return Vec::new();
    };
    let Some(plugin) = state.plugin.as_mut() else {
        return Vec::new();
    };

    match plugin.deliver_action(instance, render_id, action) {
        // A rejected `host.*` action is dropped by the host with its own
        // diagnostic, so the Shell sends nothing further (Requirement 12.10).
        Ok(delivery) => handle_location_events(state, delivery.events),
        Err(error) => {
            plugin.record_runtime_diagnostic(
                Severity::Warning,
                format!("The action could not be delivered: {error}"),
            );
            diagnostics::refresh(state)
        }
    }
}

/// Files one template or view note through the runtime diagnostics
/// (Requirement 11.6).
pub fn file_note(state: &mut AppState, note: &RenderNote) -> Vec<Command> {
    file_warning(state, note.message.clone());
    diagnostics::refresh(state)
}

/// Records one `Warning` diagnostic with no plugin attached.
pub(crate) fn file_warning(state: &mut AppState, message: String) {
    if let Some(plugin) = state.plugin.as_ref() {
        plugin.record_runtime_diagnostic(Severity::Warning, message);
    }
}
