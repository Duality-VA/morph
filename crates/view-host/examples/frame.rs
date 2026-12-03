//! Run the frame on a fake folder tree:
//! `cargo run -p view-host --example frame`.
//!
//! The example shows a fake plugin Definition using every Primitive and echoes
//! each emitted action to stdout and into the Definition's status text.
//!
//! Demo keys, for the manual check:
//!
//! - `F1` content (the default)
//! - `F2` blank
//! - `F3` loading
//! - `F4` empty
//! - `F5` switch template: table → tree → grid (shown in the View_Area)
//! - `Ctrl+G` turn the template groups on or off
//! - `Ctrl+L` load a 10,000-entry template store
//! - `Ctrl+S` return to the small fixture store
//! - `F6` no matches (filter `txt`)
//! - `F7` cannot open
//! - `F8` view failed
//! - `F9` no views
//! - `F10` notification with details
//! - `F11` running operation with a queue
//! - `F12` diagnostics drawer with fake rows
//!
//! New folder, Rename, Delete and Shift+Delete open the matching Dialog. A
//! dialog name containing `/` is rejected with the `Separator` rule; every
//! other accepted dialog closes and raises a result notification.

use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

use iced::event::{self, Event};
use iced::keyboard;
use iced::{Element, Font, Subscription, Task};
use view_model::action::{Action, ActionKey, ActionValue, SessionId};
use view_model::field::{ElementId, FieldRef, Fraction};
use view_model::filter::name_matches;
use view_model::format::FixedOffset;
use view_model::node::{Align, ButtonStyle, Layout, ScrollDirection, SelectOption, ViewNode};
use view_model::palette::ThemeMode;
use view_model::selection::Selection;
use view_model::template::{CardsSpec, GridSpec, Group, TableSpec, TileSize};
use view_model::tokens::{TextSize, Tone, Weight};

use view_host::frame::diagnostics::DiagnosticRow;
use view_host::frame::dialog::{DialogRequest, new_folder_name};
use view_host::frame::message::{
    Effect, FrameMessage, HostRequest, HostUpdate, NavKind, NavTarget,
};
use view_host::frame::notify::{DetailLine, NotificationSpec, result_notification};
use view_host::frame::state::{
    DisplaySettings, FrameState, ListingSummary, Location, LocationPath, OperationLabel,
    OperationStatus, PathStyle, Place, PlaceKind, PluginRef, SelectionSummary, Writability,
};
use view_host::template::{
    self, EntryStore, FixtureStore, RenderCtx, StoreEntry, TemplateKind, TemplateMessage,
    TemplateMetrics, TemplateOutput, TemplateState,
};
use view_host::view_area::model::{ActiveView, ListingPhase, ViewFailure, ViewSource};
use view_host::view_area::{ViewArea, ViewAreaMessage, ViewAreaOutput, restore_task};
use view_host::{Assets, INTER_BOLD, INTER_REGULAR};

#[derive(Debug, Clone)]
enum Message {
    Frame(FrameMessage),
    View(ViewAreaMessage),
    Template(TemplateMessage),
    Demo(DemoKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DemoKey {
    Content,
    Blank,
    Loading,
    Empty,
    NoMatches,
    CannotOpen,
    ViewFailed,
    NoViews,
    Notification,
    Operation,
    Drawer,
    TemplateNext,
    Groups,
    BigStore,
    SmallStore,
}

fn home_path() -> LocationPath {
    let style = LocationPath::host_style();
    let (root, segments) = if style == PathStyle::Windows {
        ("C:".to_owned(), vec!["Users".to_owned(), "ana".to_owned()])
    } else {
        ("/".to_owned(), vec!["home".to_owned(), "ana".to_owned()])
    };

    LocationPath {
        style,
        root,
        segments,
    }
}

fn root_path() -> LocationPath {
    LocationPath {
        style: LocationPath::host_style(),
        root: if LocationPath::host_style() == PathStyle::Windows {
            "C:".to_owned()
        } else {
            "/".to_owned()
        },
        segments: Vec::new(),
    }
}

fn child(path: &LocationPath, name: &str) -> LocationPath {
    let mut child = path.clone();
    child.segments.push(name.to_owned());
    child
}

fn action(name: &str) -> Action {
    Action::new(BTreeMap::from([(
        ActionKey::Name("type".to_owned()),
        ActionValue::String(name.to_owned()),
    )]))
    .expect("valid action")
}

fn id(name: &str) -> ElementId {
    ElementId::new(name).expect("valid id")
}

fn text(value: &str, tone: Tone) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Md,
        tone,
        weight: Weight::Regular,
        wrap: false,
        sizing: Default::default(),
    }
}

fn fake_definition(status: &str) -> ViewNode {
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Sm),
        align: Align::Start,
        padding: Some(view_model::tokens::Space::Lg),
        children: vec![
            text("Fake plugin view", Tone::Default),
            ViewNode::Row(Layout {
                gap: Some(view_model::tokens::Space::Xs),
                align: Align::Center,
                padding: None,
                children: vec![
                    text("Every primitive:", Tone::Muted),
                    ViewNode::Badge {
                        label: "demo".to_owned(),
                        tone: Tone::Accent,
                    },
                    ViewNode::Icon {
                        asset: None,
                        name: view_model::icon::IconName::Star,
                        tone: Tone::Warning,
                        size: TextSize::Md,
                    },
                ],
                ..Layout::default()
            }),
            ViewNode::Container {
                padding: Some(view_model::tokens::Space::Sm),
                tone: view_model::tokens::SurfaceTone::Raised,
                border: true,
                child: Box::new(text(status, Tone::Default)),
                size: Default::default(),
                align_x: None,
                align_y: None,
                max_width: None,
                radius: Default::default(),
            },
            ViewNode::Scrollable {
                id: Some(id("demo-scroll")),
                direction: ScrollDirection::Vertical,
                child: Box::new(column_of_rows()),
                size: Default::default(),
            },
            ViewNode::Divider,
            ViewNode::Progress {
                value: Fraction::from_f64(0.4).expect("finite"),
                tone: Tone::Accent,
            },
            ViewNode::Row(Layout {
                gap: Some(view_model::tokens::Space::Sm),
                align: Align::Center,
                padding: None,
                children: vec![
                    ViewNode::Button {
                        label: Some("Demo action".to_owned()),
                        icon: Some(view_model::icon::IconName::Check),
                        style: ButtonStyle::Primary,
                        on_press: Some(action("demo.open")),
                        size: Default::default(),
                    },
                    ViewNode::Button {
                        label: Some("Secondary".to_owned()),
                        icon: None,
                        style: ButtonStyle::Secondary,
                        on_press: Some(action("demo.secondary")),
                        size: Default::default(),
                    },
                    ViewNode::Button {
                        label: Some("Ghost".to_owned()),
                        icon: None,
                        style: ButtonStyle::Ghost,
                        on_press: Some(action("demo.ghost")),
                        size: Default::default(),
                    },
                ],
                ..Layout::default()
            }),
            ViewNode::Input {
                id: id("demo-input"),
                value: "type here".to_owned(),
                placeholder: Some("Search…".to_owned()),
                on_change: Some(action("demo.change")),
                on_submit: Some(action("demo.submit")),
            },
            ViewNode::Toggle {
                id: id("demo-toggle"),
                label: "Demo toggle".to_owned(),
                value: false,
                on_toggle: Some(action("demo.toggle")),
            },
            ViewNode::Select {
                id: id("demo-select"),
                options: vec![
                    SelectOption {
                        value: "one".to_owned(),
                        label: "One".to_owned(),
                    },
                    SelectOption {
                        value: "two".to_owned(),
                        label: "Two".to_owned(),
                    },
                ],
                value: Some("one".to_owned()),
                on_select: Some(action("demo.select")),
            },
            ViewNode::Table(TableSpec {
                columns: TableSpec::default_columns(),
                sort: None,
                groups: None,
                folders_first: true,
                ..TableSpec::default()
            }),
        ],
        ..Layout::default()
    })
}

fn column_of_rows() -> ViewNode {
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Start,
        padding: None,
        children: (0..12)
            .map(|index| text(&format!("Scrolled row {index}"), Tone::Muted))
            .collect(),
        ..Layout::default()
    })
}

struct Example {
    frame: FrameState,
    assets: Assets,
    view_area: ViewArea,
    status: String,
    folders: BTreeMap<String, Vec<String>>,
    locations: BTreeMap<String, LocationPath>,
    history: Vec<LocationPath>,
    history_index: usize,
    store: EntryStore,
    selection: Selection,
    template_state: Option<TemplateState>,
    template_kind: TemplateKind,
    groups_on: bool,
    big_store: bool,
}

impl Example {
    fn new(assets: Assets) -> Self {
        let home = home_path();
        let mut frame = FrameState::new(DisplaySettings::default());
        frame.home = Some(home.clone());
        frame.places = vec![
            Place::from_parts(PlaceKind::Home, home.clone(), "Home"),
            Place::from_parts(PlaceKind::Filesystem, root_path(), "Filesystem"),
        ];
        frame.pane.location = Some(Location {
            path: home.clone(),
            writability: Writability::Writable,
        });
        frame.pane.listing = ListingSummary {
            item_count: 4,
            ..Default::default()
        };

        let now = Instant::now();
        let mut view_area = ViewArea::new(now);
        view_area.set_listing(ListingPhase::Complete);
        view_area.set_definition(fake_definition("Ready"), demo_source());

        let mut example = Self {
            frame,
            assets,
            view_area,
            status: "Ready".to_owned(),
            folders: BTreeMap::new(),
            locations: BTreeMap::new(),
            history: vec![home.clone()],
            history_index: 0,
            store: EntryStore::default(),
            selection: Selection::default(),
            template_state: None,
            template_kind: TemplateKind::Table,
            groups_on: false,
            big_store: false,
        };

        let docs = child(&home, "docs");
        let projects = child(&home, "projects");

        for (path, entries) in [
            (&home, vec!["docs", "notes.txt", "photo.png", "projects"]),
            (&docs, vec!["report.txt", "budget.csv"]),
            (&projects, vec!["morph", "readme.md"]),
        ] {
            example.folders.insert(
                path.display_string(),
                entries.into_iter().map(str::to_owned).collect(),
            );
            example
                .locations
                .insert(path.display_string(), path.clone());
        }

        example.frame.pane.listing = example.listing_for(&home, "");
        let _ = example.show_template();
        example
    }

    /// Builds a plain Store_Entry for a fixture name.
    fn fixture_entry(name: &str, id: &str, is_dir: bool) -> StoreEntry {
        if is_dir {
            return FixtureStore::dir(id, name);
        }

        let ext = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        let mut entry = FixtureStore::file_with_ext(id, name, &ext);
        entry.size = Some(name.len() as u64 * 512);
        entry.modified = Some(1_700_000_000_000);
        entry
    }

    fn current_path(&self) -> Option<LocationPath> {
        self.frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.clone())
    }

    /// Fills the Entry_Store from the fixture folders, or with 10,000 files.
    fn load_store(&mut self) {
        let Some(location) = self.current_path() else {
            self.store = EntryStore::default();
            return;
        };

        if self.big_store {
            let entries: Vec<StoreEntry> = (0..10_000)
                .map(|index| {
                    let name = format!("file{index:05}.txt");
                    let mut entry =
                        FixtureStore::file_with_ext(&format!("file{index}"), &name, "txt");
                    entry.size = Some(index * 1_024);
                    entry.modified = Some(1_700_000_000_000 - index as i64);
                    entry
                })
                .collect();
            self.store = FixtureStore::store(entries);
            return;
        }

        let names = self
            .folders
            .get(&location.display_string())
            .cloned()
            .unwrap_or_default();
        let entries: Vec<StoreEntry> = names
            .iter()
            .map(|name| {
                let path = child(&location, name);
                Self::fixture_entry(
                    name,
                    name,
                    self.folders.contains_key(&path.display_string()),
                )
            })
            .collect();
        let mut store = FixtureStore::store(entries);

        for name in &names {
            let path = child(&location, name);
            if let Some(children) = self.folders.get(&path.display_string()) {
                store.set_children(
                    SessionId::new(name),
                    children
                        .iter()
                        .map(|child_name| {
                            let child_path = child(&path, child_name);
                            Self::fixture_entry(
                                child_name,
                                &format!("{name}/{child_name}"),
                                self.folders.contains_key(&child_path.display_string()),
                            )
                        })
                        .collect(),
                );
            }
        }

        self.store = store;
    }

    /// The active Template_Node for the Example's kind and group switch.
    fn template_node(&self) -> ViewNode {
        let groups = self.groups_on.then(|| {
            vec![Group {
                id: "pinned".to_owned(),
                title: "Pinned".to_owned(),
                ids: self
                    .store
                    .entries()
                    .iter()
                    .take(2)
                    .map(|entry| entry.id.clone())
                    .collect(),
            }]
        });
        let table = || TableSpec {
            columns: TableSpec::default_columns(),
            sort: None,
            groups: groups.clone(),
            folders_first: true,
            ..TableSpec::default()
        };

        match self.template_kind {
            TemplateKind::Table => ViewNode::Table(table()),
            TemplateKind::Tree => ViewNode::Tree(table()),
            TemplateKind::Grid => ViewNode::Grid(GridSpec {
                title: FieldRef::Name,
                subtitle: Some(FieldRef::Size),
                badges: None,
                tile: TileSize::Md,
                sort: None,
                groups,
                group_by: None,
                summary: Vec::new(),
                folders_first: true,
            }),
            // UI: task 3.27 draws the cards tile shape.
            TemplateKind::Cards => ViewNode::Cards(CardsSpec {
                groups,
                ..CardsSpec::default()
            }),
        }
    }

    /// Loads the fixture store and shows (or keeps) the template Definition.
    fn show_template(&mut self) -> Task<Message> {
        self.view_area.set_listing(ListingPhase::Complete);
        self.view_area.set_view(ActiveView::Ready);
        self.load_store();

        let node = self.template_node();
        let config = template::config_from(&node).expect("the node is a template");
        let metrics = TemplateMetrics::new(self.frame.settings.density, config.tile_size());
        let outputs = match self.template_state.as_mut() {
            Some(state) => {
                // The store was just replaced; refresh before keeping the new node.
                let mut outputs = state.refresh(&self.store, &self.selection);
                outputs.extend(state.keep(&config, &self.store, &self.selection, metrics));
                outputs
            }
            None => {
                let (state, notes) = TemplateState::create(&config, &self.store, metrics);
                self.template_state = Some(state);
                notes.into_iter().map(TemplateOutput::Note).collect()
            }
        };
        let task = self.apply_template_outputs(outputs);
        let applied = self.view_area.set_definition(node, demo_source());
        Task::batch([task, restore_task(applied.restore)])
    }

    fn refresh_selection_summary(&mut self) {
        let entries = self
            .selection
            .ids()
            .iter()
            .filter_map(|id| self.store.get(id))
            .map(|entry| (entry.kind, entry.size));
        self.frame.pane.selection = SelectionSummary::from_entries(entries);
    }

    /// Answers an Expand for the folder in the current fixture location.
    fn list_children(&mut self, id: &SessionId) {
        let Some(location) = self.current_path() else {
            return;
        };
        let path = child(&location, id.as_str());
        let Some(names) = self.folders.get(&path.display_string()).cloned() else {
            println!(
                "template list request for an unknown folder: {}",
                id.as_str()
            );
            return;
        };
        let entries: Vec<StoreEntry> = names
            .iter()
            .map(|name| {
                let child_path = child(&path, name);
                Self::fixture_entry(
                    name,
                    &format!("{}/{name}", id.as_str()),
                    self.folders.contains_key(&child_path.display_string()),
                )
            })
            .collect();
        self.store.set_children(id.clone(), entries);
        println!("template list request answered: {}", id.as_str());
    }

    /// Applies every output a template message produced.
    fn apply_template_outputs(&mut self, outputs: Vec<TemplateOutput>) -> Task<Message> {
        let mut task = Task::none();
        for output in outputs {
            match output {
                TemplateOutput::Selection(selection) => {
                    self.selection = selection;
                    self.refresh_selection_summary();
                }
                TemplateOutput::Action(action) => {
                    if action.action_type() == "host.open" {
                        println!("template host.open: {action:?}");
                    } else {
                        println!("template action: {action:?}");
                    }
                }
                TemplateOutput::Expand(id) => {
                    self.list_children(&id);
                    if let Some(state) = self.template_state.as_mut() {
                        let outputs = state.refresh(&self.store, &self.selection);
                        task = Task::batch([task, self.apply_template_outputs(outputs)]);
                    }
                }
                TemplateOutput::Collapse(id) => {
                    println!("template collapse: {}", id.as_str());
                }
                TemplateOutput::Frame(message) => {
                    task = Task::batch([task, self.frame_update(message)]);
                }
                TemplateOutput::Note(note) => println!("render note: {}", note.message),
            }
        }
        task
    }

    fn palette(&self) -> view_model::palette::Palette {
        match self.frame.settings.theme.resolve(self.frame.system_mode) {
            ThemeMode::Light => self.assets.light,
            ThemeMode::Dark => self.assets.dark,
        }
    }

    fn listing_for(&self, path: &LocationPath, filter: &str) -> ListingSummary {
        let entries = self
            .folders
            .get(&path.display_string())
            .cloned()
            .unwrap_or_default();
        let item_count = entries
            .iter()
            .filter(|name| name_matches(name, filter))
            .count() as u64;
        ListingSummary {
            item_count,
            ..Default::default()
        }
    }

    fn refresh_listing(&self, updates: &mut Vec<HostUpdate>) {
        let Some(location) = &self.frame.pane.location else {
            return;
        };
        updates.push(HostUpdate::Listing(
            self.listing_for(&location.path, &self.frame.pane.filter),
        ));
    }

    fn navigate(&mut self, target: &NavTarget, updates: &mut Vec<HostUpdate>) {
        let Some(current) = self
            .frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.clone())
        else {
            return;
        };

        let (target, how) = match target {
            NavTarget::Back => {
                if self.history_index == 0 {
                    return;
                }
                self.history_index -= 1;
                (self.history[self.history_index].clone(), NavKind::Back)
            }
            NavTarget::Forward => {
                if self.history_index + 1 >= self.history.len() {
                    return;
                }
                self.history_index += 1;
                (self.history[self.history_index].clone(), NavKind::Forward)
            }
            NavTarget::Up => {
                let mut target = current;
                if target.segments.pop().is_none() {
                    return;
                }
                (target, NavKind::New)
            }
            NavTarget::Crumb { depth } => {
                let mut target = current;
                target.segments.truncate(*depth);
                (target, NavKind::New)
            }
            NavTarget::Place { index } => {
                let Some(place) = self.frame.places.get(*index) else {
                    return;
                };
                (place.path.clone(), NavKind::New)
            }
            NavTarget::Typed(text) => {
                let Some(target) = self.locations.get(text.trim()) else {
                    updates.push(HostUpdate::PathRejected {
                        reason: format!("not a folder: {text}"),
                    });
                    return;
                };
                (target.clone(), NavKind::New)
            }
        };

        if how == NavKind::New {
            self.history.truncate(self.history_index + 1);
            self.history.push(target.clone());
            self.history_index = self.history.len() - 1;
        }

        updates.push(HostUpdate::Navigated {
            location: Location {
                path: target.clone(),
                writability: Writability::Writable,
            },
            how,
        });
        updates.push(HostUpdate::Listing(self.listing_for(&target, "")));
    }

    fn selected_names(&self) -> Vec<String> {
        self.frame
            .pane
            .location
            .as_ref()
            .and_then(|location| self.folders.get(&location.path.display_string()))
            .map(|entries| {
                entries
                    .iter()
                    .take(self.frame.pane.selection.count.max(1) as usize)
                    .cloned()
                    .collect()
            })
            .unwrap_or_else(|| vec!["notes.txt".to_owned()])
    }

    fn notify(&mut self, text: &str, tone: Tone, details: Vec<DetailLine>) {
        let _ = self.frame.notifications.push(NotificationSpec {
            text: text.to_owned(),
            tone,
            details,
            raised_at: Instant::now(),
        });
    }

    fn open_dialog(&mut self, request: DialogRequest, updates: &mut Vec<HostUpdate>) {
        updates.push(HostUpdate::OpenDialog(request));
    }

    fn answer_dialog(&mut self, request: &HostRequest, updates: &mut Vec<HostUpdate>) {
        match request {
            HostRequest::CreateFolder { name } => {
                if name.contains('/') {
                    updates.push(HostUpdate::DialogRejected(
                        engine_core::error::EngineError::InvalidName {
                            name: name.clone(),
                            reason: engine_core::error::NameRule::Separator,
                        },
                    ));
                    return;
                }
                updates.push(HostUpdate::DialogClosed);
                self.notify(&format!("Created \"{name}\""), Tone::Success, Vec::new());
            }
            HostRequest::SubmitRename { name } => {
                if name.contains('/') {
                    updates.push(HostUpdate::DialogRejected(
                        engine_core::error::EngineError::InvalidName {
                            name: name.clone(),
                            reason: engine_core::error::NameRule::Separator,
                        },
                    ));
                    return;
                }
                updates.push(HostUpdate::DialogClosed);
                self.notify(&format!("Renamed to \"{name}\""), Tone::Success, Vec::new());
            }
            HostRequest::ConfirmDeletePermanently | HostRequest::ConfirmDeleteWithoutTrash => {
                updates.push(HostUpdate::DialogClosed);
                let result = result_notification(
                    OperationLabel::DeletePermanently,
                    self.frame.pane.selection.count.max(1),
                    &[],
                    &[],
                    false,
                    Instant::now(),
                    self.frame
                        .pane
                        .location
                        .as_ref()
                        .map_or(PathStyle::Unix, |location| location.path.style),
                );
                let _ = self.frame.notifications.push(result);
            }
            _ => println!("dialog request: {request:?}"),
        }
    }

    fn handle_request(&mut self, request: &HostRequest, updates: &mut Vec<HostUpdate>) {
        match request {
            HostRequest::Navigate(target) => self.navigate(target, updates),
            HostRequest::Refresh
            | HostRequest::FilterChanged(_)
            | HostRequest::ShowHiddenChanged(_) => self.refresh_listing(updates),
            HostRequest::NewFolder => {
                let style = self
                    .frame
                    .pane
                    .location
                    .as_ref()
                    .map_or(PathStyle::Unix, |location| location.path.style);
                let existing = self
                    .frame
                    .pane
                    .location
                    .as_ref()
                    .and_then(|location| self.folders.get(&location.path.display_string()))
                    .cloned()
                    .unwrap_or_default();
                let name = new_folder_name(existing.iter().map(String::as_str), style);
                self.open_dialog(DialogRequest::NewFolder { name }, updates);
            }
            HostRequest::Rename => {
                let name = self.selected_names().into_iter().next().unwrap_or_default();
                self.open_dialog(
                    DialogRequest::Rename {
                        name,
                        is_folder: false,
                    },
                    updates,
                );
            }
            HostRequest::Trash => {
                let names = self.selected_names();
                self.open_dialog(
                    DialogRequest::NoTrash {
                        count: names.len() as u64,
                        names,
                    },
                    updates,
                );
            }
            HostRequest::DeletePermanently => {
                let names = self.selected_names();
                self.open_dialog(
                    DialogRequest::DeletePermanently {
                        count: names.len() as u64,
                        names,
                    },
                    updates,
                );
            }
            HostRequest::CreateFolder { .. }
            | HostRequest::SubmitRename { .. }
            | HostRequest::ConfirmDeletePermanently
            | HostRequest::ConfirmDeleteWithoutTrash => self.answer_dialog(request, updates),
            HostRequest::OpenDiagnostics => {
                self.frame.diagnostics.open = true;
                self.frame.diagnostics.set_rows(vec![
                    DiagnosticRow {
                        plugin: Some(PluginRef::new("notes")),
                        plugin_label: "Notes".to_owned(),
                        view: Some("All notes".to_owned()),
                        phase: Some("render".to_owned()),
                        message: "Demo diagnostic row".to_owned(),
                        time_ms: 0,
                    },
                    DiagnosticRow {
                        plugin: Some(PluginRef::new("tables")),
                        plugin_label: "Tables".to_owned(),
                        view: None,
                        phase: Some("scrape".to_owned()),
                        message: "A second demo row".to_owned(),
                        time_ms: 1_000,
                    },
                ]);
            }
            HostRequest::Cut => {
                let cut: HashSet<SessionId> = self.selection.ids().iter().cloned().collect();
                println!("template cut: {} entries", cut.len());
                self.store.set_cut(cut);
            }
            _ => println!("frame request: {request:?}"),
        }
    }

    fn show_demo(&mut self, demo: DemoKey) -> Task<Message> {
        let now = Instant::now();
        match demo {
            DemoKey::Content => {
                self.frame.pane.listing.item_count = 4;
                self.frame.pane.filter.clear();
                self.view_area.set_listing(ListingPhase::Complete);
                self.view_area.set_view(ActiveView::Ready);
                let applied = self
                    .view_area
                    .set_definition(fake_definition("Content"), demo_source());
                return restore_task(applied.restore);
            }
            DemoKey::Blank => {
                self.view_area
                    .set_listing(ListingPhase::Pending { since: now });
                self.view_area.set_view(ActiveView::Ready);
            }
            DemoKey::Loading => {
                self.view_area.set_listing(ListingPhase::Pending {
                    since: now - Duration::from_millis(200),
                });
                self.view_area.set_view(ActiveView::Ready);
            }
            DemoKey::Empty => {
                self.frame.pane.listing.item_count = 0;
                self.frame.pane.filter.clear();
                self.view_area.set_listing(ListingPhase::Complete);
                self.view_area.set_view(ActiveView::Ready);
            }
            DemoKey::NoMatches => {
                self.frame.pane.listing.item_count = 0;
                self.frame.pane.filter = "txt".to_owned();
                self.view_area.set_listing(ListingPhase::Complete);
                self.view_area.set_view(ActiveView::Ready);
            }
            DemoKey::CannotOpen => {
                self.view_area.set_listing(ListingPhase::Failed(
                    engine_core::error::EngineError::io(
                        engine_core::error::IoKind::TimedOut,
                        "demo",
                    ),
                ));
            }
            DemoKey::ViewFailed => {
                self.view_area.set_listing(ListingPhase::Complete);
                self.view_area.set_view(ActiveView::Failed(ViewFailure {
                    plugin: PluginRef::new("demo"),
                    plugin_name: "Demo plugin".to_owned(),
                    view_title: "Demo view".to_owned(),
                    reason: "The plugin panicked while rendering".to_owned(),
                }));
            }
            DemoKey::NoViews => {
                self.view_area.set_listing(ListingPhase::Complete);
                self.view_area.set_view(ActiveView::NoViews {
                    plugin_dir: Some("/home/ana/.local/share/morph/plugins".to_owned()),
                });
            }
            DemoKey::Notification => self.notify(
                "Copied 2 items",
                Tone::Success,
                vec![DetailLine {
                    path: "docs/report.txt".to_owned(),
                    reason: "Permission denied".to_owned(),
                }],
            ),
            DemoKey::TemplateNext => {
                self.template_kind = match self.template_kind {
                    TemplateKind::Table => TemplateKind::Tree,
                    TemplateKind::Tree => TemplateKind::Grid,
                    TemplateKind::Grid => TemplateKind::Cards,
                    TemplateKind::Cards => TemplateKind::Table,
                };
                self.status = format!("Template: {:?}", self.template_kind);
                return self.show_template();
            }
            DemoKey::Groups => {
                self.groups_on = !self.groups_on;
                self.status = format!("Groups: {}", self.groups_on);
                return self.show_template();
            }
            DemoKey::BigStore => {
                self.big_store = true;
                self.status = "10,000 entries".to_owned();
                return self.show_template();
            }
            DemoKey::SmallStore => {
                self.big_store = false;
                self.status = "Fixture store".to_owned();
                return self.show_template();
            }
            DemoKey::Operation => {
                self.frame.operation = Some(OperationStatus {
                    kind: OperationLabel::Copy,
                    items_total: 3,
                    items_done: 1,
                    bytes_total: 0,
                    bytes_done: 0,
                });
                self.frame.queued_operations = 2;
            }
            DemoKey::Drawer => {
                self.frame.diagnostics.open = true;
                self.frame.diagnostics.set_rows(vec![DiagnosticRow {
                    plugin: Some(PluginRef::new("demo")),
                    plugin_label: "Demo".to_owned(),
                    view: Some("Demo view".to_owned()),
                    phase: Some("render".to_owned()),
                    message: "A fake diagnostic row".to_owned(),
                    time_ms: 0,
                }]);
            }
        }

        Task::none()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Frame(message) => self.frame_update(message),
            Message::View(message) => {
                let output = self.view_area.update(message, self.frame.captures_input());
                match output {
                    ViewAreaOutput::Action(action) => {
                        println!("view action: {action:?}");
                        self.status = format!("Action: {}", action.action_type());
                        let applied = self
                            .view_area
                            .set_definition(fake_definition(&self.status), demo_source());
                        restore_task(applied.restore)
                    }
                    ViewAreaOutput::Frame(message) => self.frame_update(message),
                    ViewAreaOutput::Request(request) => {
                        let mut updates = Vec::new();
                        self.handle_request(&request, &mut updates);
                        let mut task = Task::none();
                        for update in updates {
                            task =
                                Task::batch([task, self.frame_update(FrameMessage::Host(update))]);
                        }
                        task
                    }
                    ViewAreaOutput::Note(note) => {
                        println!("render note: {}", note.message);
                        Task::none()
                    }
                    ViewAreaOutput::Nothing => Task::none(),
                }
            }
            Message::Demo(demo) => self.show_demo(demo),
            Message::Template(message) => {
                let Some(state) = self.template_state.as_mut() else {
                    return Task::none();
                };
                let outputs = state.update(
                    message,
                    &self.store,
                    &self.selection,
                    self.frame.captures_input(),
                );
                self.apply_template_outputs(outputs)
            }
        }
    }

    fn frame_update(&mut self, message: FrameMessage) -> Task<Message> {
        // A new location starts a new View_Instance; the template state ends.
        if matches!(&message, FrameMessage::Host(HostUpdate::Navigated { .. })) {
            if let Some(state) = self.template_state.take() {
                state.discard();
            }
            self.selection = Selection::default();
            self.big_store = false;
            self.frame.pane.selection = SelectionSummary::default();
        }

        let effects = view_host::reduce(&mut self.frame, message.clone());
        let mut updates = Vec::new();

        for effect in &effects {
            match effect {
                Effect::Request(request) => self.handle_request(request, &mut updates),
                // The frame dropped every field's focus; the view area must
                // forget the focused input too, or a re-render would steal
                // the focus back (design, Id memory).
                Effect::BlurFields => self.view_area.blurred(),
                _ => {}
            }
        }
        for update in updates {
            let _ = view_host::reduce(&mut self.frame, FrameMessage::Host(update));
        }

        // A density change rebuilds only the Band layout (12.9, R20).
        if matches!(message, FrameMessage::SetDensity(_))
            && let Some(state) = self.template_state.as_mut()
        {
            let metrics = TemplateMetrics::new(self.frame.settings.density, state.tile_size());
            let outputs = state.set_metrics(metrics, &self.selection);
            let task = self.apply_template_outputs(outputs);
            return Task::batch([task, view_host::run_effects(effects).map(Message::Frame)]);
        }

        view_host::run_effects(effects).map(Message::Frame)
    }

    fn view(&self) -> Element<'_, Message> {
        let map: &'static dyn Fn(ViewAreaMessage) -> Message = &view_message;
        let ctx = RenderCtx {
            assets: &self.assets,
            palette: self.palette(),
            density: self.frame.settings.density,
            scale: self.frame.settings.font_scale,
            zone: FixedOffset::UTC,
            focus: self.frame.focus,
            captures_input: self.frame.captures_input(),
            now_ms: 0,
            scraping: false,
            thumbs: &view_host::template::NO_THUMBS,
            roles: &view_host::template::NoRoles,
        };
        let state = self.template_state.as_ref();
        let selection = &self.selection;
        let store = &self.store;
        let slot = template_slot(store, state, selection, ctx);
        let area = self
            .view_area
            .view(&self.frame, &self.assets, map, Some(&slot));
        view_host::view(&self.frame, &self.assets, area, Message::Frame)
    }

    fn theme(&self) -> iced::Theme {
        let mode = self.frame.settings.theme.resolve(self.frame.system_mode);
        view_host::theme::iced_theme(&self.palette(), mode)
    }

    fn subscription(&self) -> Subscription<Message> {
        let frame = view_host::subscription(&self.frame).map(Message::Frame);
        let view = self.view_area.subscription().map(Message::View);
        let demo = event::listen_with(|event, _status, _window| match event {
            Event::Keyboard(keyboard::Event::KeyPressed { key, modifiers, .. }) => {
                if modifiers.control() {
                    let keyboard::Key::Character(text) = key else {
                        return None;
                    };
                    let demo = match text.as_str() {
                        "g" | "G" => DemoKey::Groups,
                        "l" | "L" => DemoKey::BigStore,
                        "s" | "S" => DemoKey::SmallStore,
                        _ => return None,
                    };
                    return Some(Message::Demo(demo));
                }

                let keyboard::Key::Named(named) = key else {
                    return None;
                };
                let demo = match named {
                    keyboard::key::Named::F1 => DemoKey::Content,
                    keyboard::key::Named::F2 => DemoKey::Blank,
                    keyboard::key::Named::F3 => DemoKey::Loading,
                    keyboard::key::Named::F4 => DemoKey::Empty,
                    keyboard::key::Named::F5 => DemoKey::TemplateNext,
                    keyboard::key::Named::F6 => DemoKey::NoMatches,
                    keyboard::key::Named::F7 => DemoKey::CannotOpen,
                    keyboard::key::Named::F8 => DemoKey::ViewFailed,
                    keyboard::key::Named::F9 => DemoKey::NoViews,
                    keyboard::key::Named::F10 => DemoKey::Notification,
                    keyboard::key::Named::F11 => DemoKey::Operation,
                    keyboard::key::Named::F12 => DemoKey::Drawer,
                    _ => return None,
                };
                Some(Message::Demo(demo))
            }
            _ => None,
        });

        Subscription::batch([frame, view, demo])
    }
}

fn view_message(message: ViewAreaMessage) -> Message {
    Message::View(message)
}

fn template_message(message: TemplateMessage) -> Message {
    Message::Template(message)
}

/// The template slot's message mapping, alive for the element's lifetime.
static TEMPLATE_MESSAGE: fn(TemplateMessage) -> Message = template_message;

/// The slot closure with explicit lifetimes for `ViewArea::view`.
fn template_slot<'a>(
    store: &'a EntryStore,
    state: Option<&'a TemplateState>,
    selection: &'a Selection,
    ctx: RenderCtx<'a>,
) -> impl Fn(&'a ViewNode) -> Element<'a, Message> {
    move |node| match (template::config_from(node), state) {
        (Some(config), Some(state)) => {
            template::render(store, state, selection, config, ctx, &TEMPLATE_MESSAGE)
        }
        _ => iced::widget::text("No template state").into(),
    }
}

/// The plugin identity the Example's fake Definition claims to come from.
fn demo_source() -> ViewSource {
    ViewSource {
        plugin: PluginRef::new("demo"),
        plugin_name: "Demo plugin".to_owned(),
        view_title: "Demo view".to_owned(),
    }
}

fn main() -> iced::Result {
    let assets = match Assets::load() {
        Ok(assets) => assets,
        Err(error) => {
            eprintln!("morph frame example: {error}");
            std::process::exit(1);
        }
    };

    iced::application(
        move || {
            (
                Example::new(assets.clone()),
                view_host::system_theme().map(Message::Frame),
            )
        },
        Example::update,
        Example::view,
    )
    .title("Morph — frame example")
    .theme(Example::theme)
    .subscription(Example::subscription)
    .font(INTER_REGULAR)
    .font(INTER_BOLD)
    .default_font(Font::with_name("Inter"))
    .window(iced::window::Settings {
        size: view_host::frame::metrics::DEFAULT_WINDOW.into(),
        min_size: Some(view_host::frame::metrics::MIN_WINDOW.into()),
        ..Default::default()
    })
    .run()
}
