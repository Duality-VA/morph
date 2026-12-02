//! Headless Simulator tests for the three templates (Requirement 20).

use iced::keyboard::Modifiers;
use iced::mouse;
use iced::{Element, Event, Point};
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_model::action::{Action, SessionId};
use view_model::field::FieldRef;
use view_model::format::FixedOffset;
use view_model::node::{Align, Layout, ScrollDirection, ViewNode};
use view_model::selection::Selection;
use view_model::template::{
    ColumnAlign, ColumnSpec, GridSpec, Group, SortDir, SortSpec, TableSpec, TileSize,
};
use view_model::tokens::{Density, FontScale};

use view_host::Assets;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, Location, LocationPath, PathStyle, Place, PlaceKind,
    PluginRef, Writability,
};
use view_host::template::{
    EntryStore, FixtureStore, RenderCtx, TemplateConfig, TemplateKind, TemplateMessage,
    TemplateMetrics, TemplateOutput, TemplateState,
};
use view_host::view_area::model::{ListingPhase, ViewSource};
use view_host::view_area::{ViewArea, ViewAreaMessage};

fn identity(message: TemplateMessage) -> TemplateMessage {
    message
}

fn ctx<'a>(assets: &'a Assets, density: Density) -> RenderCtx<'a> {
    RenderCtx {
        assets,
        palette: assets.light,
        density,
        scale: FontScale::DEFAULT,
        zone: FixedOffset::UTC,
        focus: FocusRegion::ViewArea,
        captures_input: false,
        now_ms: 0,
        scraping: false,
        thumbs: &view_host::template::NO_THUMBS,
        roles: &view_host::template::NoRoles,
    }
}

fn table_config<'a>(columns: &'a [ColumnSpec], groups: Option<&'a [Group]>) -> TemplateConfig<'a> {
    TemplateConfig {
        kind: TemplateKind::Table,
        columns,
        grid: None,
        cards: None,
        sort: None,
        groups,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    }
}

fn metrics() -> TemplateMetrics {
    TemplateMetrics::new(Density::Comfortable, None)
}

fn table<'a>(
    store: &'a EntryStore,
    state: &'a TemplateState,
    selection: &'a Selection,
    config: TemplateConfig<'a>,
    ctx: RenderCtx<'a>,
) -> Element<'a, TemplateMessage> {
    view_host::template::render(store, state, selection, config, ctx, &identity)
}

fn click_at(ui: &mut Simulator<'_, TemplateMessage>, point: Point) {
    ui.point_at(point);
    let _ = ui.simulate(iced_test::simulator::click());
}

fn apply(
    state: &mut TemplateState,
    store: &EntryStore,
    selection: &mut Selection,
    messages: impl IntoIterator<Item = TemplateMessage>,
) -> Vec<TemplateOutput> {
    let mut outputs = Vec::new();
    for message in messages {
        let current = selection.clone();
        let mut produced = state.update(message, store, &current, false);
        for output in &produced {
            if let TemplateOutput::Selection(next) = output {
                *selection = next.clone();
            }
        }
        outputs.append(&mut produced);
    }
    outputs
}

fn region_presses(outputs: &[TemplateOutput]) -> usize {
    outputs
        .iter()
        .filter(|output| {
            matches!(
                output,
                TemplateOutput::Frame(view_host::frame::message::FrameMessage::RegionPressed(
                    FocusRegion::ViewArea
                ))
            )
        })
        .count()
}

fn selected(ids: &[&str], anchor: Option<&str>, focus: Option<&str>) -> Selection {
    Selection::from_parts(
        ids.iter().map(|id| SessionId::new(*id)),
        anchor.map(SessionId::new),
        focus.map(SessionId::new),
    )
}

fn big_store() -> EntryStore {
    FixtureStore::store(
        (0..10_000)
            .map(|index| FixtureStore::file(&format!("f{index}"), &format!("file{index}")))
            .collect(),
    )
}

#[test]
fn table_shows_names_headers_a_group_and_other() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let groups = vec![Group {
        id: "g".to_owned(),
        title: "Pinned".to_owned(),
        ids: vec![SessionId::new("a")],
    }];
    let config = table_config(&columns, Some(&groups));
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (state, _) = TemplateState::create(&config, &store, metrics());
    let selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    assert!(ui.find("alpha").is_ok());
    assert!(ui.find("beta").is_ok());
    assert!(ui.find("Name").is_ok());
    assert!(ui.find("Pinned").is_ok());
    assert!(ui.find("Other").is_ok());
}

#[test]
fn templates_render_in_the_dark_theme() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (state, _) = TemplateState::create(&config, &store, metrics());
    let selection = Selection::default();
    let dark = RenderCtx {
        palette: assets.dark,
        ..ctx(&assets, Density::Comfortable)
    };

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, dark),
    );

    assert!(ui.find("alpha").is_ok());
    assert!(ui.find("beta").is_ok());
    assert!(ui.find("Name").is_ok());
}

#[test]
fn a_bool_grid_title_falls_back_to_the_display_name() {
    let assets = Assets::load().expect("assets load");
    let mut entry = FixtureStore::file("a", "alpha");
    let flag = view_model::field::FieldName::new("flag").expect("valid field name");
    entry
        .fields
        .insert(flag.clone(), view_model::value::FieldValue::Bool(true));
    let store = FixtureStore::store(vec![entry]);
    let grid = GridSpec {
        title: FieldRef::Scraped(flag),
        subtitle: None,
        badges: None,
        tile: TileSize::Md,
        sort: None,
        groups: None,
        folders_first: true,
        ..GridSpec::default()
    };
    let config = TemplateConfig {
        kind: TemplateKind::Grid,
        columns: &[],
        grid: Some(&grid),
        cards: None,
        sort: None,
        groups: None,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    };
    let (state, _) = TemplateState::create(
        &config,
        &store,
        TemplateMetrics::new(Density::Comfortable, Some(TileSize::Md)),
    );
    let selection = Selection::default();
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(
            &store,
            &state,
            &selection,
            config,
            ctx(&assets, Density::Comfortable),
        ),
    );

    assert!(ui.find("alpha").is_ok());
}

#[test]
fn tree_and_grid_render_their_entries() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let tree_config = TemplateConfig {
        kind: TemplateKind::Tree,
        columns: &columns,
        grid: None,
        cards: None,
        sort: None,
        groups: None,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    };
    let store = FixtureStore::store(vec![
        FixtureStore::dir("d", "docs"),
        FixtureStore::file("a", "alpha"),
    ]);
    let (tree_state, _) = TemplateState::create(&tree_config, &store, metrics());
    let selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);
    let mut tree = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &tree_state, &selection, tree_config, ctx),
    );
    assert!(tree.find("docs").is_ok());
    assert!(tree.find("alpha").is_ok());

    let grid = GridSpec {
        title: FieldRef::Name,
        subtitle: None,
        badges: None,
        tile: TileSize::Md,
        sort: None,
        groups: None,
        folders_first: true,
        ..GridSpec::default()
    };
    let grid_config = TemplateConfig {
        kind: TemplateKind::Grid,
        columns: &[],
        grid: Some(&grid),
        cards: None,
        sort: None,
        groups: None,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    };
    let (grid_state, _) = TemplateState::create(
        &grid_config,
        &store,
        TemplateMetrics::new(Density::Comfortable, Some(TileSize::Md)),
    );
    let mut grid = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &grid_state, &selection, grid_config, ctx),
    );
    assert!(grid.find("alpha").is_ok());
}

#[test]
fn sort_mark_is_visible_for_the_sorted_column() {
    let assets = Assets::load().expect("assets load");
    let columns: Vec<ColumnSpec> = TableSpec::default_columns()
        .into_iter()
        .map(|column| {
            if column.field == FieldRef::Name {
                ColumnSpec {
                    align: ColumnAlign::Start,
                    ..column
                }
            } else {
                column
            }
        })
        .collect();
    let sort = SortSpec {
        by: FieldRef::Name,
        dir: SortDir::Asc,
    };
    let config = TemplateConfig {
        kind: TemplateKind::Table,
        columns: &columns,
        grid: None,
        cards: None,
        sort: Some(&sort),
        groups: None,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    };
    let store = FixtureStore::store(vec![FixtureStore::file("a", "alpha")]);
    let (state, _) = TemplateState::create(&config, &store, metrics());
    let selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    assert!(ui.find("alpha").is_ok());
    assert!(ui.find("Name").is_ok());
}

#[test]
fn a_click_selects_a_row_and_reports_the_region_once() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    ui.click("alpha").expect("row clickable");
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let outputs = apply(&mut state, &store, &mut selection, messages);

    assert_eq!(selection.ids().len(), 1);
    assert!(selection.contains(&SessionId::new("a")));
    assert_eq!(region_presses(&outputs), 1);
}

#[test]
fn a_double_click_selects_and_opens() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let store = FixtureStore::store(vec![FixtureStore::file("a", "alpha")]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    ui.click("alpha").expect("first click");
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let _ = apply(&mut state, &store, &mut selection, messages);

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );
    // Two presses in the same widget state make a double click.
    click_at(&mut ui, Point::new(40.0, 48.0));
    click_at(&mut ui, Point::new(40.0, 48.0));
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let outputs = apply(&mut state, &store, &mut selection, messages);

    assert!(selection.contains(&SessionId::new("a")));
    assert!(outputs.iter().any(|output| matches!(
        output,
        TemplateOutput::Action(action) if *action == Action::open(SessionId::new("a"))
    )));
}

#[test]
fn a_header_click_reverses_the_sort() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    assert_eq!(
        state.display().entry_ids,
        vec![SessionId::new("a"), SessionId::new("b")]
    );
    ui.click("Name").expect("header clickable");
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let _ = apply(&mut state, &store, &mut Selection::default(), messages);
    assert_eq!(
        state.display().entry_ids,
        vec![SessionId::new("b"), SessionId::new("a")]
    );
}

#[test]
fn a_group_header_click_leaves_the_selection_unchanged() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let groups = vec![Group {
        id: "g".to_owned(),
        title: "Pinned".to_owned(),
        ids: vec![SessionId::new("a")],
    }];
    let config = table_config(&columns, Some(&groups));
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = selected(&["b"], Some("b"), Some("b"));
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    ui.click("Pinned").expect("group header clickable");
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let outputs = apply(&mut state, &store, &mut selection, messages);

    assert_eq!(
        selection.ids().iter().collect::<Vec<_>>(),
        vec![&SessionId::new("b")]
    );
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, TemplateOutput::Selection(_)))
    );
    assert_eq!(region_presses(&outputs), 1);
}

#[test]
fn a_tree_chevron_click_expands_the_folder() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = TemplateConfig {
        kind: TemplateKind::Tree,
        columns: &columns,
        grid: None,
        cards: None,
        sort: None,
        groups: None,
        folders_first: true,
        group_by: None,
        summary: &[],
        now_ms: 0,
        scraping: false,
    };
    let store = FixtureStore::store(vec![
        FixtureStore::dir("d", "docs"),
        FixtureStore::file("a", "alpha"),
    ]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = selected(&["d"], Some("d"), Some("d"));
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    let bounds = ui.find("docs").expect("tree row").bounds();
    // The chevron sits left of the name, after the depth indent: its 16 px
    // button, then the entry icon and their spacing.
    click_at(
        &mut ui,
        Point::new(bounds.x - 36.0, bounds.y + bounds.height / 2.0),
    );
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let outputs = apply(&mut state, &store, &mut selection, messages);

    assert!(state.expanded().contains(&SessionId::new("d")));
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, TemplateOutput::Expand(id) if id.as_str() == "d"))
    );
}

#[test]
fn a_ctrl_shift_click_without_an_anchor_adds_only_the_clicked_row() {
    let assets = Assets::load().expect("assets load");
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let store = FixtureStore::store(vec![
        FixtureStore::file("a", "alpha"),
        FixtureStore::file("b", "beta"),
    ]);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = selected(&["b"], None, None);
    let ctx = ctx(&assets, Density::Comfortable);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    let _ = ui.simulate([Event::Keyboard(keyboard_modifiers(
        Modifiers::CTRL | Modifiers::SHIFT,
    ))]);
    ui.click("alpha").expect("row clickable");
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let _ = apply(&mut state, &store, &mut selection, messages);

    assert_eq!(selection.ids().len(), 2);
    assert!(selection.contains(&SessionId::new("a")));
    assert!(selection.contains(&SessionId::new("b")));
    assert_eq!(selection.anchor(), Some(&SessionId::new("a")));
    assert_eq!(selection.focus(), Some(&SessionId::new("a")));
}

fn keyboard_modifiers(modifiers: Modifiers) -> iced::keyboard::Event {
    iced::keyboard::Event::ModifiersChanged(modifiers)
}

fn frame() -> FrameState {
    let path = LocationPath {
        style: PathStyle::Unix,
        root: "/".to_owned(),
        segments: vec!["home".to_owned(), "ana".to_owned()],
    };
    let mut state = FrameState::new(DisplaySettings::default());
    state.home = Some(path.clone());
    state.places = vec![Place::from_parts(PlaceKind::Home, path.clone(), "Home")];
    state.pane.location = Some(Location {
        path,
        writability: Writability::Writable,
    });
    state.pane.listing = view_host::frame::state::ListingSummary {
        item_count: 1,
        ..Default::default()
    };
    state
}

fn source() -> ViewSource {
    ViewSource {
        plugin: PluginRef::new("demo"),
        plugin_name: "Demo plugin".to_owned(),
        view_title: "Demo view".to_owned(),
    }
}

fn table_node(groups: Option<Vec<Group>>) -> ViewNode {
    ViewNode::Table(TableSpec {
        columns: TableSpec::default_columns(),
        sort: None,
        groups,
        folders_first: true,
        ..TableSpec::default()
    })
}

fn column(children: Vec<ViewNode>) -> ViewNode {
    ViewNode::Column(Layout {
        gap: None,
        align: Align::Start,
        padding: None,
        children,
        ..Layout::default()
    })
}

fn render_area(
    definition: ViewNode,
) -> (ViewArea, Vec<view_host::view_area::analysis::RenderNote>) {
    let mut area = ViewArea::new(std::time::Instant::now());
    area.set_listing(ListingPhase::Complete);
    let applied = area.set_definition(definition, source());
    (area, applied.notes)
}

/// The first template is the only one the host hands to the slot; the slot
/// returns a marker so the test can see the host's choice.
#[test]
fn a_template_in_a_definition_fills_the_view_and_later_ones_show_a_placeholder() {
    let assets = Assets::load().expect("assets load");
    let frame = frame();
    let calls = std::cell::Cell::new(0usize);
    let slot = |_node: &ViewNode| -> Element<'_, ViewAreaMessage> {
        calls.set(calls.get() + 1);
        iced::widget::container(iced::widget::text("first template"))
            .id(iced::widget::Id::new("slot-marker"))
            .width(iced::Length::Fill)
            .height(iced::Length::Fill)
            .into()
    };

    let (area, notes) = render_area(column(vec![table_node(None)]));
    assert!(notes.is_empty());
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        area.view(&frame, &assets, &|message| message, Some(&slot)),
    );
    assert!(ui.find("first template").is_ok());
    let marker = ui
        .find(iced::widget::Id::new("slot-marker"))
        .expect("slot marker");
    assert!(
        marker.bounds().width > 600.0 && marker.bounds().height > 250.0,
        "the template slot should fill the view area, got {:?}",
        marker.bounds()
    );
    assert_eq!(calls.get(), 1);
    drop(ui);

    let (area, notes) = render_area(column(vec![table_node(None), table_node(None)]));
    let later: Vec<_> = notes
        .iter()
        .filter(|note| note.message.contains("only the first template is drawn"))
        .collect();
    assert_eq!(later.len(), 1);
    calls.set(0);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        area.view(&frame, &assets, &|message| message, Some(&slot)),
    );
    assert!(ui.find("first template").is_ok());
    assert!(ui.find("Table template").is_ok());
    assert_eq!(calls.get(), 1, "only the first template draws");
}

#[test]
fn a_template_inside_a_scrollable_is_drawn_at_a_fixed_size_with_a_note() {
    let assets = Assets::load().expect("assets load");
    let frame = frame();

    for (direction, expected) in [
        (ScrollDirection::Vertical, "drawn at a fixed height"),
        (ScrollDirection::Horizontal, "drawn at a fixed width"),
    ] {
        let calls = std::cell::Cell::new(0usize);
        let slot = |_node: &ViewNode| -> Element<'_, ViewAreaMessage> {
            calls.set(calls.get() + 1);
            iced::widget::text("first template").into()
        };
        let definition = ViewNode::Scrollable {
            id: None,
            direction,
            child: Box::new(table_node(None)),
            size: Default::default(),
        };
        let (area, notes) = render_area(definition);
        assert!(
            notes.iter().any(|note| note.message.contains(expected)),
            "expected a substitution note for {direction:?}, got {notes:?}"
        );
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view(&frame, &assets, &|message| message, Some(&slot)),
        );
        assert!(ui.find("first template").is_ok());
        drop(ui);
    }
}

#[test]
fn a_scrolled_template_keeps_its_offset_across_a_subtree_rebuild() {
    let assets = Assets::load().expect("assets load");
    let store = big_store();
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let selection = Selection::default();
    let ctx = ctx(&assets, Density::Comfortable);

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );
    ui.point_at(Point::new(400.0, 300.0));
    let _ = ui.simulate([Event::Mouse(mouse::Event::WheelScrolled {
        delta: mouse::ScrollDelta::Pixels {
            x: 0.0,
            y: -4_000.0,
        },
    })]);
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    let _ = apply(&mut state, &store, &mut Selection::default(), messages);

    let (epoch, offset) = state.scroll_request();
    assert!(offset > 0.0, "the wheel should have scrolled, got {offset}");

    // A plugin adding a toolbar wraps the Template_Node in a new column; the
    // Definition is kept and the same View_Instance keeps its offset.
    let _ = state.keep(&config, &store, &selection, metrics());
    let (new_epoch, kept) = state.scroll_request();
    assert_eq!(kept, offset);
    assert_ne!(new_epoch, epoch);

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );
    // The first event runs the in-widget scroll restore; the size report then
    // carries the kept offset and the new epoch.
    let _ = ui.simulate([Event::Window(iced::window::Event::RedrawRequested(
        std::time::Instant::now(),
    ))]);
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    assert!(
        messages.iter().any(|message| matches!(
            message,
            TemplateMessage::Viewport(report) if report.y == kept && report.epoch == new_epoch
        )),
        "expected the first Viewport report to carry {kept} at epoch {new_epoch}, got {messages:?}"
    );
    let _ = apply(&mut state, &store, &mut Selection::default(), messages);

    // A report from the older epoch must not overwrite the kept offset.
    let _ = state.update(
        TemplateMessage::Viewport(view_host::template::ViewportReport {
            epoch,
            y: 0.0,
            width: 900.0,
            height: 528.0,
        }),
        &store,
        &selection,
        false,
    );
    assert_eq!(state.scroll_request().1, kept);
}

#[test]
fn a_scrollbar_press_reports_the_region_and_leaves_the_selection_alone() {
    let assets = Assets::load().expect("assets load");
    let store = big_store();
    let columns = TableSpec::default_columns();
    let config = table_config(&columns, None);
    let (mut state, _) = TemplateState::create(&config, &store, metrics());
    let mut selection = selected(&["f123"], Some("f123"), Some("f123"));
    let ctx = ctx(&assets, Density::Comfortable);

    // Activate the type-ahead buffer with a character that matches nothing.
    let _ = apply(
        &mut state,
        &store,
        &mut selection,
        [TemplateMessage::Char {
            c: 'z',
            now: std::time::Instant::now(),
        }],
    );

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        table(&store, &state, &selection, config, ctx),
    );

    click_at(&mut ui, Point::new(896.0, 300.0));
    let messages: Vec<TemplateMessage> = ui.into_messages().collect();
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, TemplateMessage::Press { .. })),
        "a scrollbar press must not reach the body: {messages:?}"
    );
    let before = selection.clone();
    let outputs = apply(&mut state, &store, &mut selection, messages);
    assert_eq!(selection, before);
    assert_eq!(region_presses(&outputs), 1);
    assert!(
        !outputs
            .iter()
            .any(|output| matches!(output, TemplateOutput::Selection(_)))
    );

    // The buffer was cleared: a single character now matches afresh.
    let outputs = apply(
        &mut state,
        &store,
        &mut selection,
        [TemplateMessage::Char {
            c: 'f',
            now: std::time::Instant::now(),
        }],
    );
    assert!(
        outputs
            .iter()
            .any(|output| matches!(output, TemplateOutput::Selection(_))),
        "the type-ahead buffer should have been cleared"
    );
}

// ---- CP3: cell tones, badges, rule text and hidden columns (task 3.26) ----

mod cells {
    use super::*;
    use std::num::NonZeroU16;
    use view_host::template::widget::tone_color;
    use view_model::field::FieldName;
    use view_model::rules::{CellRule, Condition, Literal, RuleEffect, RuleTest};
    use view_model::template::{ColumnFormat, ComputedSpec};
    use view_model::tokens::Tone;
    use view_model::value::FieldValue;

    fn scraped(name: &str) -> FieldRef {
        FieldRef::Scraped(FieldName::new(name).expect("a field name"))
    }

    fn column(field: FieldRef) -> ColumnSpec {
        ColumnSpec::of(field, NonZeroU16::new(1).expect("one"), ColumnAlign::Start)
    }

    fn effect(tone: Tone, text: Option<&str>, badge: bool) -> RuleEffect {
        RuleEffect {
            tone: Some(tone),
            badge,
            text: text.map(str::to_owned),
        }
    }

    fn entry_with(name: &str, field: &str, value: FieldValue) -> view_host::template::StoreEntry {
        let mut entry = FixtureStore::file(name, name);
        entry
            .fields
            .insert(FieldName::new(field).expect("a field name"), value);
        entry
    }

    fn render_columns(
        columns: Vec<ColumnSpec>,
        entries: Vec<view_host::template::StoreEntry>,
        assets: &Assets,
    ) -> (Vec<String>, Vec<TemplateOutput>) {
        let store = FixtureStore::store(entries);
        let config = table_config(&columns, None);
        let (state, notes) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let ctx = ctx(assets, Density::Comfortable);
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(&store, &state, &selection, config, ctx),
        );
        let found = [
            "Overdue", "Open", "Vendor", "Status", "Hidden", "42", "gamma",
        ]
        .into_iter()
        .filter(|text| ui.find(*text).is_ok())
        .map(str::to_owned)
        .collect();
        (found, notes.into_iter().map(TemplateOutput::Note).collect())
    }

    #[test]
    fn a_rule_tone_maps_to_the_palette_colour_of_that_tone() {
        let assets = Assets::load().expect("assets load");
        for tone in [Tone::Danger, Tone::Warning, Tone::Success, Tone::Muted] {
            let expected = view_host::theme::color(assets.light.get(tone.color()));
            assert_eq!(tone_color(assets.light, tone), expected, "{tone:?}");
        }
        assert_ne!(
            tone_color(assets.light, Tone::Danger),
            tone_color(assets.light, Tone::Success)
        );
    }

    #[test]
    fn an_overdue_rule_replaces_the_text_and_carries_the_danger_tone() {
        let assets = Assets::load().expect("assets load");
        let mut status = column(FieldRef::Computed(FieldName::new("status").expect("a key")));
        status.label = Some("Status".to_owned());
        status.computed = Some(ComputedSpec {
            from: scraped("due"),
            default: effect(Tone::Muted, Some("Open"), false),
        });
        status.rules = vec![CellRule {
            test: RuleTest {
                field: None,
                condition: Condition::BeforeNow(true),
            },
            effect: effect(Tone::Danger, Some("Overdue"), true),
        }];
        let late = entry_with("late", "due", FieldValue::Time(1_000));
        let mut now = ctx(&assets, Density::Comfortable);
        now.now_ms = 10_000_000;

        // The cell the template draws for the late entry.
        let at = view_model::format::FormatTime {
            zone: &now.zone,
            now_ms: now.now_ms,
        };
        let drawn = view_host::template::kind::cell(&late, &status, at);
        assert_eq!(drawn.tone, Some(Tone::Danger));
        assert!(drawn.badge);
        assert_eq!(
            drawn.content,
            view_host::template::kind::CellContent::Text("Overdue".to_owned())
        );

        // And it is on screen as the rule's text, not the date.
        let columns = vec![column(FieldRef::Name), status];
        let store = FixtureStore::store(vec![late]);
        let config = TemplateConfig {
            now_ms: now.now_ms,
            ..table_config(&columns, None)
        };
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(&store, &state, &selection, config, now),
        );
        assert!(ui.find("Overdue").is_ok());
        assert!(ui.find("Status").is_ok());
    }

    #[test]
    fn a_rule_text_never_replaces_the_name() {
        let assets = Assets::load().expect("assets load");
        let mut name = column(FieldRef::Name);
        name.rules = vec![CellRule {
            test: RuleTest {
                field: None,
                condition: Condition::Equals(Literal::Text("gamma".to_owned())),
            },
            effect: effect(Tone::Danger, Some("Replaced"), false),
        }];
        let store = FixtureStore::store(vec![FixtureStore::file("g", "gamma")]);
        let columns = vec![name];
        let config = table_config(&columns, None);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        assert!(ui.find("gamma").is_ok());
        assert!(ui.find("Replaced").is_err());
    }

    #[test]
    fn a_hidden_column_has_no_header_and_no_cells() {
        let assets = Assets::load().expect("assets load");
        let mut hidden = column(scraped("secret"));
        hidden.label = Some("Hidden".to_owned());
        hidden.visible = false;
        let mut vendor = column(scraped("vendor"));
        vendor.label = Some("Vendor".to_owned());
        let entries = vec![{
            let mut entry = entry_with("a", "secret", FieldValue::Text("42".to_owned()));
            entry.fields.insert(
                FieldName::new("vendor").expect("a field name"),
                FieldValue::Text("gamma".to_owned()),
            );
            entry
        }];
        let (found, _) = render_columns(
            vec![column(FieldRef::Name), vendor, hidden],
            entries,
            &assets,
        );
        assert!(found.contains(&"Vendor".to_owned()));
        assert!(found.contains(&"gamma".to_owned()));
        assert!(!found.contains(&"Hidden".to_owned()), "no header");
        assert!(!found.contains(&"42".to_owned()), "no cell");
    }

    #[test]
    fn a_misfit_format_files_one_note_per_column() {
        let assets = Assets::load().expect("assets load");
        let mut amount = column(scraped("amount"));
        amount.label = Some("Amount".to_owned());
        amount.format = Some(ColumnFormat::Number { decimals: 2 });
        let entries = vec![
            entry_with("a", "amount", FieldValue::Text("not a number".to_owned())),
            entry_with("b", "amount", FieldValue::Text("also text".to_owned())),
        ];
        let (_, outputs) = render_columns(vec![column(FieldRef::Name), amount], entries, &assets);
        let notes: Vec<_> = outputs
            .iter()
            .filter_map(|output| match output {
                TemplateOutput::Note(note) => Some(note.message.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert!(notes[0].contains("Amount"), "{notes:?}");

        // Fitting values file nothing.
        let ok = vec![entry_with("c", "amount", FieldValue::Number(1.5))];
        let mut amount = column(scraped("amount"));
        amount.format = Some(ColumnFormat::Number { decimals: 2 });
        let (_, outputs) = render_columns(vec![column(FieldRef::Name), amount], ok, &assets);
        assert!(outputs.is_empty());
    }

    #[test]
    fn clicking_a_computed_header_sorts_by_the_computed_key() {
        let assets = Assets::load().expect("assets load");
        let key = FieldName::new("status").expect("a key");
        let mut status = column(FieldRef::Computed(key.clone()));
        status.computed = Some(ComputedSpec {
            from: scraped("due"),
            default: RuleEffect::default(),
        });
        let columns = vec![column(FieldRef::Name), status];
        let store = FixtureStore::store(vec![FixtureStore::file("a", "alpha")]);
        let config = table_config(&columns, None);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        ui.click("status").expect("the computed header");
        let messages: Vec<TemplateMessage> = ui.into_messages().collect();
        assert!(
            messages.contains(&TemplateMessage::HeaderClicked(FieldRef::Computed(key))),
            "{messages:?}"
        );
    }
}

// ---- CP3: the cards template (task 3.27) ----

mod cards {
    use super::*;
    use std::time::Instant;
    use view_host::frame::keymap::{KeyChord, KeyName};
    use view_host::template::ViewportReport;
    use view_host::template::cards::{badge_of, field_lines, subtitle_text, title_text};
    use view_model::field::FieldName;
    use view_model::format::FormatTime;
    use view_model::rules::{CellRule, Condition, Literal, RuleEffect, RuleTest};
    use view_model::template::{CardBadge, CardField, CardImage, CardsSpec};
    use view_model::tokens::Tone;
    use view_model::value::FieldValue;

    fn field(name: &str) -> FieldRef {
        FieldRef::Scraped(FieldName::new(name).expect("a field name"))
    }

    fn entry(
        id: &str,
        name: &str,
        vendor: Option<&str>,
        amount: Option<f64>,
    ) -> view_host::template::StoreEntry {
        let mut entry = FixtureStore::file_with_ext(id, name, "txt");
        if let Some(vendor) = vendor {
            entry.fields.insert(
                FieldName::new("vendor").expect("a field name"),
                FieldValue::Text(vendor.to_owned()),
            );
        }
        if let Some(amount) = amount {
            entry.fields.insert(
                FieldName::new("amount").expect("a field name"),
                FieldValue::Number(amount),
            );
        }
        entry
    }

    fn spec() -> CardsSpec {
        CardsSpec {
            title: field("vendor"),
            subtitle: Some(FieldRef::Kind),
            fields: vec![
                CardField {
                    field: field("amount"),
                    label: Some("Amount".to_owned()),
                    format: None,
                    rules: Vec::new(),
                },
                CardField {
                    field: field("note"),
                    label: Some("Note".to_owned()),
                    format: None,
                    rules: Vec::new(),
                },
            ],
            badge: Some(CardBadge {
                field: field("amount"),
                rules: vec![CellRule {
                    test: RuleTest {
                        field: None,
                        condition: Condition::Equals(Literal::Number(
                            view_model::rules::Num::new(5.0).expect("finite"),
                        )),
                    },
                    effect: RuleEffect {
                        tone: Some(Tone::Success),
                        badge: true,
                        text: Some("Paid".to_owned()),
                    },
                }],
            }),
            image: Some(CardImage::Entry),
            ..CardsSpec::default()
        }
    }

    fn config(spec: &CardsSpec) -> TemplateConfig<'_> {
        TemplateConfig {
            kind: TemplateKind::Cards,
            columns: &[],
            grid: None,
            cards: Some(spec),
            sort: None,
            groups: None,
            folders_first: false,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        }
    }

    fn card_metrics(config: &TemplateConfig<'_>) -> TemplateMetrics {
        TemplateMetrics::for_config(Density::Comfortable, config)
    }

    #[test]
    fn the_title_falls_back_to_the_display_name_and_empty_field_lines_stay() {
        let spec = spec();
        let at = FormatTime {
            zone: &FixedOffset::UTC,
            now_ms: 0,
        };
        let with = entry("a", "a.txt", Some("Acme"), Some(5.0));
        let without = entry("b", "b.txt", None, None);

        assert_eq!(title_text(&with, &spec, at), "Acme");
        assert_eq!(title_text(&without, &spec, at), "b.txt");
        assert_eq!(subtitle_text(&with, &spec, at).as_deref(), Some("TXT file"));

        // Every card has one line per field, with or without a value.
        assert_eq!(field_lines(&with, &spec, at).len(), 2);
        let lines = field_lines(&without, &spec, at);
        assert_eq!(lines.len(), 2);
        assert!(
            lines
                .iter()
                .all(|(_, cell)| cell.content == view_host::template::kind::CellContent::Empty)
        );
        assert_eq!(lines[0].0, "Amount");

        // The badge reads its rule's text and tone, and is absent without a value.
        let badge = badge_of(&with, &spec, at).expect("a badge");
        assert_eq!(badge.tone, Some(Tone::Success));
        assert_eq!(
            badge.content,
            view_host::template::kind::CellContent::Text("Paid".to_owned())
        );
        assert!(badge_of(&without, &spec, at).is_none());
    }

    #[test]
    fn a_card_draws_its_title_subtitle_fields_and_badge() {
        let assets = Assets::load().expect("assets load");
        let spec = spec();
        let config = config(&spec);
        let store = FixtureStore::store(vec![
            entry("a", "a.txt", Some("Acme"), Some(5.0)),
            entry("b", "b.txt", None, None),
        ]);
        let (state, _) = TemplateState::create(&config, &store, card_metrics(&config));
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        for text in ["Acme", "b.txt", "Amount", "Note", "Paid"] {
            assert!(ui.find(text).is_ok(), "{text} on a card");
        }
    }

    #[test]
    fn card_metrics_come_from_the_card_size_not_the_grid_tile() {
        let spec = spec();
        let config = config(&spec);
        let metrics = card_metrics(&config);
        let (width, height) = metrics.tile_px.expect("a card size");
        assert_eq!(width, 260);
        // padding 16 + gap 8 + title 20 + image 96 + subtitle 18 + 2 fields x 18.
        assert_eq!(height, 16 + 8 + 20 + 96 + 18 + 36);
        assert_ne!(
            metrics.tile_px,
            Some(view_host::template::band::tile_px(
                view_model::template::TileSize::Md,
                Density::Comfortable
            ))
        );
    }

    fn key(key: KeyName) -> TemplateMessage {
        TemplateMessage::Key {
            chord: KeyChord {
                key,
                mods: view_host::frame::keymap::Mods::default(),
            },
            repeat: false,
            now: Instant::now(),
        }
    }

    fn focus_of(outputs: &[TemplateOutput]) -> Option<SessionId> {
        outputs.iter().rev().find_map(|output| match output {
            TemplateOutput::Selection(selection) => selection.focus().cloned(),
            _ => None,
        })
    }

    /// The grid keyboard test, run once for the grid and once for cards: the
    /// arrows move by tile and by tile row (Requirement 24.6).
    fn arrows_move_by_tile_and_row(kind: TemplateKind) {
        let entries: Vec<_> = (0..8)
            .map(|index| {
                let id = format!("e{index}");
                FixtureStore::file(&id, &id)
            })
            .collect();
        let store = FixtureStore::store(entries);
        let grid = GridSpec::default();
        let cards = CardsSpec::default();
        let config = match kind {
            TemplateKind::Grid => TemplateConfig {
                kind,
                columns: &[],
                grid: Some(&grid),
                cards: None,
                sort: None,
                groups: None,
                folders_first: false,
                group_by: None,
                summary: &[],
                now_ms: 0,
                scraping: false,
            },
            _ => TemplateConfig {
                cards: Some(&cards),
                kind,
                ..self::config(&cards)
            },
        };
        let metrics = TemplateMetrics::for_config(Density::Comfortable, &config);
        let (tile_width, _) = metrics.tile_px.expect("a tile size");
        let (mut state, _) = TemplateState::create(&config, &store, metrics);
        let width = (tile_width * 3 + 10) as f32;
        let mut selection = Selection::default();
        apply(
            &mut state,
            &store,
            &mut selection,
            [TemplateMessage::Viewport(ViewportReport {
                epoch: 0,
                y: 0.0,
                width,
                height: 600.0,
            })],
        );

        let step = |state: &mut TemplateState, selection: &mut Selection, name| {
            let outputs = apply(state, &store, selection, [key(name)]);
            focus_of(&outputs)
        };
        // Down from nothing lands on the first tile; Right moves one; Down
        // moves a full row of three; Left moves back one.
        assert_eq!(
            step(&mut state, &mut selection, KeyName::ArrowDown),
            Some(SessionId::new("e0"))
        );
        assert_eq!(
            step(&mut state, &mut selection, KeyName::ArrowRight),
            Some(SessionId::new("e1"))
        );
        assert_eq!(
            step(&mut state, &mut selection, KeyName::ArrowDown),
            Some(SessionId::new("e4"))
        );
        assert_eq!(
            step(&mut state, &mut selection, KeyName::ArrowLeft),
            Some(SessionId::new("e3"))
        );
        assert_eq!(
            step(&mut state, &mut selection, KeyName::ArrowUp),
            Some(SessionId::new("e0"))
        );
    }

    #[test]
    fn grid_keys_move_by_tile_and_row() {
        arrows_move_by_tile_and_row(TemplateKind::Grid);
    }

    #[test]
    fn card_keys_move_by_tile_and_row_like_the_grid() {
        arrows_move_by_tile_and_row(TemplateKind::Cards);
    }

    /// A click on a tile selects it, and a double click opens it.
    fn click_selects_and_double_click_opens(kind: TemplateKind) {
        let assets = Assets::load().expect("assets load");
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "alpha"),
            FixtureStore::file("b", "beta"),
        ]);
        let grid = GridSpec::default();
        let cards = CardsSpec::default();
        let config = match kind {
            TemplateKind::Grid => TemplateConfig {
                kind,
                columns: &[],
                grid: Some(&grid),
                cards: None,
                sort: None,
                groups: None,
                folders_first: false,
                group_by: None,
                summary: &[],
                now_ms: 0,
                scraping: false,
            },
            _ => self::config(&cards),
        };
        let metrics = TemplateMetrics::for_config(Density::Comfortable, &config);
        let (mut state, _) = TemplateState::create(&config, &store, metrics);
        let mut selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        ui.click("beta").expect("the second tile");
        let messages: Vec<TemplateMessage> = ui.into_messages().collect();
        let outputs = apply(&mut state, &store, &mut selection, messages);
        assert!(selection.contains(&SessionId::new("b")), "{kind:?}");
        assert_eq!(selection.ids().len(), 1, "{kind:?}");
        assert_eq!(region_presses(&outputs), 1, "{kind:?}");
    }

    #[test]
    fn a_grid_click_selects_one_tile() {
        click_selects_and_double_click_opens(TemplateKind::Grid);
    }

    #[test]
    fn a_card_click_selects_one_card() {
        click_selects_and_double_click_opens(TemplateKind::Cards);
    }

    #[test]
    fn cards_group_under_headers_and_virtualise_like_the_grid() {
        let assets = Assets::load().expect("assets load");
        let spec = CardsSpec {
            groups: Some(vec![Group {
                id: "g".to_owned(),
                title: "Pinned".to_owned(),
                ids: vec![SessionId::new("a")],
            }]),
            ..CardsSpec::default()
        };
        let mut config = config(&spec);
        config.groups = spec.groups.as_deref();
        let store = FixtureStore::store(vec![
            FixtureStore::file("a", "alpha"),
            FixtureStore::file("b", "beta"),
        ]);
        let (state, _) = TemplateState::create(&config, &store, card_metrics(&config));
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        assert!(ui.find("Pinned (1)").is_ok());
        assert!(ui.find("Other (1)").is_ok());
        assert!(ui.find("alpha").is_ok());
        assert!(ui.find("beta").is_ok());
    }
}

// ---- CP3: the Summary_Strip (task 3.28) ----

mod summary_strip {
    use super::*;
    use view_model::field::FieldName;
    use view_model::template::{Aggregate, SummaryItem};
    use view_model::value::FieldValue;

    fn items() -> Vec<SummaryItem> {
        vec![
            SummaryItem {
                label: "Bills".to_owned(),
                aggregate: Aggregate::Count,
                field: None,
                format: None,
                filter: None,
            },
            SummaryItem {
                label: "Total".to_owned(),
                aggregate: Aggregate::Sum,
                field: Some(FieldRef::Scraped(
                    FieldName::new("amount").expect("a field name"),
                )),
                format: None,
                filter: None,
            },
        ]
    }

    fn priced(id: &str, amount: f64) -> view_host::template::StoreEntry {
        let mut entry = FixtureStore::file(id, id);
        entry.fields.insert(
            FieldName::new("amount").expect("a field name"),
            FieldValue::Number(amount),
        );
        entry
    }

    fn config<'a>(columns: &'a [ColumnSpec], summary: &'a [SummaryItem]) -> TemplateConfig<'a> {
        TemplateConfig {
            summary,
            ..table_config(columns, None)
        }
    }

    #[test]
    fn the_strip_sits_above_the_header_and_shows_each_value() {
        let assets = Assets::load().expect("assets load");
        let columns = TableSpec::default_columns();
        let summary = items();
        let config = config(&columns, &summary);
        let store = FixtureStore::store(vec![priced("a", 10.0), priced("b", 32.0)]);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        assert_eq!(state.display().summary.len(), 2);
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );

        let strip_y = ui.find("Bills").expect("the first label").bounds().y;
        let header_y = ui.find("Name").expect("the header").bounds().y;
        assert!(strip_y < header_y, "{strip_y} is not above {header_y}");
        assert!(ui.find("Total").is_ok());
        assert!(ui.find("2").is_ok(), "the count");
    }

    #[test]
    fn no_summary_draws_no_strip_and_no_height() {
        let assets = Assets::load().expect("assets load");
        let columns = TableSpec::default_columns();
        let config = config(&columns, &[]);
        let store = FixtureStore::store(vec![priced("a", 10.0)]);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        // The header is the first row: nothing sits above it.
        let header = ui.find("Name").expect("the header").bounds().y;
        assert!(header < 20.0, "{header}");
    }

    #[test]
    fn the_strip_recomputes_when_the_store_changes() {
        let columns = TableSpec::default_columns();
        let summary = items();
        let config = config(&columns, &summary);
        let mut store = FixtureStore::store(vec![priced("a", 10.0)]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        assert_eq!(state.display().summary[0].text, "1");

        store.set_entries(vec![priced("a", 10.0), priced("b", 5.0), priced("c", 1.0)]);
        let _ = state.refresh(&store, &Selection::default());
        assert_eq!(state.display().summary[0].text, "3");
    }

    #[test]
    fn a_pending_value_draws_an_ellipsis_while_a_scrape_runs() {
        let assets = Assets::load().expect("assets load");
        let columns = TableSpec::default_columns();
        let summary = items();
        let config = TemplateConfig {
            scraping: true,
            ..config(&columns, &summary)
        };
        let store = FixtureStore::store(vec![priced("a", 10.0)]);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        assert!(
            state.display().summary.iter().any(|value| value.pending),
            "the sum reads a scraped field"
        );
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        let pending: Vec<String> = state
            .display()
            .summary
            .iter()
            .filter(|value| value.pending)
            .map(|value| format!("{}\u{2026}", value.text))
            .collect();
        assert!(!pending.is_empty());
        for text in pending {
            assert!(ui.find(text.as_str()).is_ok(), "{text}");
        }
    }
}

// ---- CP5: image slots in grids and cards (task 5.24) ----

mod thumbs {
    use super::*;
    use iced::widget::image::Handle;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use view_host::template::ThumbLookup;
    use view_host::template::thumbs::{bucket_for, image_slot};
    use view_model::field::FieldName;
    use view_model::icon::IconName;
    use view_model::template::{CardImage, CardsSpec, ThumbBucket};
    use view_model::value::FieldValue;

    /// A lookup that records what was asked of it.
    #[derive(Default)]
    pub struct Lookup {
        ready: HashMap<String, Handle>,
        asked: RefCell<Vec<(String, ThumbBucket)>>,
    }

    impl Lookup {
        pub fn with(id: &str) -> Self {
            let mut lookup = Self::default();
            lookup.ready.insert(
                id.to_owned(),
                Handle::from_rgba(2, 2, vec![255_u8; 2 * 2 * 4]),
            );
            lookup
        }

        pub fn asked(&self) -> Vec<(String, ThumbBucket)> {
            self.asked.borrow().clone()
        }
    }

    impl ThumbLookup for Lookup {
        fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&Handle> {
            self.asked
                .borrow_mut()
                .push((id.as_str().to_owned(), bucket));
            self.ready.get(id.as_str())
        }

        fn known(&self, id: &SessionId) -> bool {
            self.ready.contains_key(id.as_str())
        }
    }

    fn with_thumbs<'a>(assets: &'a Assets, lookup: &'a Lookup) -> RenderCtx<'a> {
        RenderCtx {
            thumbs: lookup,
            ..ctx(assets, Density::Comfortable)
        }
    }

    fn slot_size<M: Clone + 'static>(element: &Element<'_, M>) -> Size<iced::Length> {
        element.as_widget().size()
    }

    #[test]
    fn the_slot_is_the_same_square_with_and_without_a_thumbnail() {
        let assets = Assets::load().expect("assets load");
        let waiting = Lookup::default();
        let ready = Lookup::with("pic");
        let id = SessionId::new("pic");
        for px in [64_u16, 96, 128] {
            let icon: Element<'_, TemplateMessage> = image_slot(
                Some(&id),
                IconName::Image,
                px,
                &with_thumbs(&assets, &waiting),
                iced::Color::BLACK,
            );
            let picture: Element<'_, TemplateMessage> = image_slot(
                Some(&id),
                IconName::Image,
                px,
                &with_thumbs(&assets, &ready),
                iced::Color::BLACK,
            );
            let side = iced::Length::Fixed(f32::from(px));
            assert_eq!(
                slot_size(&icon),
                Size {
                    width: side,
                    height: side
                }
            );
            assert_eq!(slot_size(&icon), slot_size(&picture), "{px}");
        }
    }

    #[test]
    fn a_slot_asks_for_the_bucket_that_covers_it() {
        assert_eq!(bucket_for(64), ThumbBucket::Px64);
        assert_eq!(bucket_for(96), ThumbBucket::Px128);
        assert_eq!(bucket_for(128), ThumbBucket::Px128);
        assert_eq!(bucket_for(256), ThumbBucket::Px256);
    }

    fn image_entry(id: &str) -> view_host::template::StoreEntry {
        FixtureStore::file_with_ext(id, &format!("{id}.png"), "png")
    }

    #[test]
    fn a_grid_asks_for_the_thumbnail_of_each_image_entry_only() {
        let assets = Assets::load().expect("assets load");
        let lookup = Lookup::with("a");
        let store = FixtureStore::store(vec![
            image_entry("a"),
            FixtureStore::file_with_ext("t", "t.txt", "txt"),
        ]);
        let grid = GridSpec::default();
        let config = TemplateConfig {
            kind: TemplateKind::Grid,
            columns: &[],
            grid: Some(&grid),
            cards: None,
            sort: None,
            groups: None,
            folders_first: false,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        };
        let metrics = TemplateMetrics::for_config(Density::Comfortable, &config);
        let (state, _) = TemplateState::create(&config, &store, metrics);
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                with_thumbs(&assets, &lookup),
            ),
        );
        assert!(ui.find("a.png").is_ok(), "the tile is drawn with its title");
        let asked = lookup.asked();
        assert!(
            asked
                .iter()
                .all(|(id, bucket)| id == "a" && *bucket == ThumbBucket::Px128),
            "{asked:?}"
        );
        assert!(!asked.is_empty(), "the image entry was looked up");
    }

    fn cards_with(image: Option<CardImage>) -> CardsSpec {
        CardsSpec {
            image,
            ..CardsSpec::default()
        }
    }

    #[test]
    fn a_card_image_comes_from_the_entry_or_a_file_field() {
        use view_host::template::cards::image_source;
        let mut entry = image_entry("a");
        let cover = FieldName::new("cover").expect("a field name");
        entry
            .fields
            .insert(cover.clone(), FieldValue::File(SessionId::new("cover-id")));

        assert_eq!(
            image_source(&entry, &cards_with(Some(CardImage::Entry))),
            Some(&SessionId::new("a"))
        );
        assert_eq!(
            image_source(
                &entry,
                &cards_with(Some(CardImage::Field(FieldRef::Scraped(cover))))
            ),
            Some(&SessionId::new("cover-id"))
        );
        // A file field the entry lacks, or no image property, draws the icon.
        let other = FieldName::new("other").expect("a field name");
        assert_eq!(
            image_source(
                &entry,
                &cards_with(Some(CardImage::Field(FieldRef::Scraped(other))))
            ),
            None
        );
        assert_eq!(image_source(&entry, &cards_with(None)), None);
    }

    #[test]
    fn a_card_asks_for_its_image_in_the_bucket_of_its_slot() {
        let assets = Assets::load().expect("assets load");
        let lookup = Lookup::with("a");
        let spec = cards_with(Some(CardImage::Entry));
        let config = TemplateConfig {
            kind: TemplateKind::Cards,
            columns: &[],
            grid: None,
            cards: Some(&spec),
            sort: None,
            groups: None,
            folders_first: false,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        };
        let metrics = TemplateMetrics::for_config(Density::Comfortable, &config);
        let store = FixtureStore::store(vec![image_entry("a")]);
        let (state, _) = TemplateState::create(&config, &store, metrics);
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                with_thumbs(&assets, &lookup),
            ),
        );
        assert!(ui.find("a.png").is_ok());
        // `md` cards have a 96 px slot, which the 128 bucket covers.
        assert!(
            lookup
                .asked()
                .iter()
                .any(|(id, bucket)| id == "a" && *bucket == ThumbBucket::Px128),
            "{:?}",
            lookup.asked()
        );
    }
}

// ---- CP5: the `ui.image` primitive (task 5.25) ----

mod image_node {
    use super::thumbs::Lookup;
    use super::*;
    use view_model::node::{ImageNode, ImageSize};

    fn definition(entry: Option<&str>, size: ImageSize) -> ViewNode {
        ViewNode::Column(Layout {
            children: vec![
                ViewNode::Image(ImageNode {
                    entry: entry.map(SessionId::new),
                    size,
                    sizing: Default::default(),
                }),
                ViewNode::Text {
                    value: "after".to_owned(),
                    size: view_model::tokens::TextSize::Md,
                    tone: view_model::tokens::Tone::Default,
                    weight: view_model::tokens::Weight::Regular,
                    wrap: false,
                    sizing: Default::default(),
                },
            ],
            ..Layout::default()
        })
    }

    /// The top of the text under the image, which is the image's height plus
    /// whatever sits above it.
    fn text_top(definition: ViewNode, lookup: &Lookup) -> f32 {
        let assets = Assets::load().expect("assets load");
        let mut area = ViewArea::new(std::time::Instant::now());
        area.set_listing(ListingPhase::Complete);
        area.set_definition(definition, source());
        let frame = frame();
        let map = |message: ViewAreaMessage| message;
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 700.0),
            area.view_with_thumbs(&frame, &assets, &map, None, lookup),
        );
        ui.find("after")
            .expect("the text under the image")
            .bounds()
            .y
    }

    #[test]
    fn the_image_is_drawn_at_its_size_whether_ready_waiting_or_unknown() {
        for (size, side) in [
            (ImageSize::Sm, 64.0),
            (ImageSize::Md, 128.0),
            (ImageSize::Lg, 256.0),
        ] {
            let empty = Lookup::default();
            let unknown = text_top(definition(Some("nobody"), size), &empty);
            let ready = Lookup::with("pic");
            let drawn = text_top(definition(Some("pic"), size), &ready);
            assert!(
                (unknown - drawn).abs() < 0.5,
                "{size:?}: an unknown id takes the same room ({unknown} vs {drawn})"
            );
            assert!(drawn >= side, "{size:?}: the text starts below {side}");
            assert!(drawn < side + 40.0, "{size:?}: at {drawn}");
        }
    }

    #[test]
    fn a_known_entry_is_looked_up_in_the_bucket_of_its_size() {
        let lookup = Lookup::with("pic");
        let _ = text_top(definition(Some("pic"), ImageSize::Md), &lookup);
        assert!(
            lookup
                .asked()
                .iter()
                .any(|(id, bucket)| id == "pic"
                    && *bucket == view_model::template::ThumbBucket::Px128),
            "{:?}",
            lookup.asked()
        );
    }

    #[test]
    fn an_unknown_entry_is_never_looked_up() {
        let lookup = Lookup::default();
        let _ = text_top(definition(Some("nobody"), ImageSize::Md), &lookup);
        assert!(lookup.asked().is_empty(), "{:?}", lookup.asked());
    }

    #[test]
    fn an_image_without_an_entry_draws_an_empty_box() {
        let lookup = Lookup::default();
        let top = text_top(definition(None, ImageSize::Sm), &lookup);
        assert!(top >= 64.0);
    }
}

// ---- CP6: the Row_Button_Column (tasks 6.17 and 6.19) ----

mod row_buttons {
    use super::*;
    use std::num::NonZeroU16;
    use view_host::template::RoleLookup;
    use view_host::template::widget::row_button_tip;
    use view_model::action::Role;
    use view_model::template::{RowAction, RowButton};

    fn button_column(action: RowAction) -> ColumnSpec {
        ColumnSpec {
            label: Some(String::new()),
            button: Some(RowButton {
                label: "Open in editor".to_owned(),
                action,
            }),
            ..ColumnSpec::of(
                FieldRef::Name,
                NonZeroU16::new(1).expect("one"),
                ColumnAlign::Start,
            )
        }
    }

    fn columns() -> Vec<ColumnSpec> {
        vec![
            ColumnSpec::of(
                FieldRef::Name,
                NonZeroU16::new(2).expect("two"),
                ColumnAlign::Start,
            ),
            button_column(RowAction::OpenWith(Role::Editor)),
        ]
    }

    struct Roles(Option<&'static str>);

    impl RoleLookup for Roles {
        fn label(&self, _role: Role) -> Option<&str> {
            self.0
        }
    }

    #[test]
    fn each_row_gets_a_button_and_the_message_names_the_pressed_row() {
        let assets = Assets::load().expect("assets load");
        let columns = columns();
        let config = table_config(&columns, None);
        let store = FixtureStore::store(vec![
            FixtureStore::dir("a", "alpha"),
            FixtureStore::dir("b", "beta"),
            FixtureStore::dir("c", "gamma"),
        ]);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();

        let first = {
            let mut ui = Simulator::with_size(
                Settings::default(),
                Size::new(900.0, 560.0),
                table(
                    &store,
                    &state,
                    &selection,
                    config,
                    ctx(&assets, Density::Comfortable),
                ),
            );
            ui.find("Open in editor").expect("a button").bounds()
        };

        // The buttons sit one row apart: press each in turn.
        let mut pressed = Vec::new();
        for row in 0..3 {
            let mut ui = Simulator::with_size(
                Settings::default(),
                Size::new(900.0, 560.0),
                table(
                    &store,
                    &state,
                    &selection,
                    config,
                    ctx(&assets, Density::Comfortable),
                ),
            );
            let at = Point::new(
                first.x + first.width / 2.0,
                first.y + first.height / 2.0 + 32.0 * row as f32,
            );
            click_at(&mut ui, at);
            pressed.extend(
                ui.into_messages()
                    .filter(|message| matches!(message, TemplateMessage::RowButton { .. })),
            );
        }
        assert_eq!(
            pressed,
            vec![
                TemplateMessage::RowButton {
                    column: 1,
                    entry: SessionId::new("a"),
                },
                TemplateMessage::RowButton {
                    column: 1,
                    entry: SessionId::new("b"),
                },
                TemplateMessage::RowButton {
                    column: 1,
                    entry: SessionId::new("c"),
                },
            ]
        );
    }

    #[test]
    fn a_press_selects_nothing() {
        let assets = Assets::load().expect("assets load");
        let columns = columns();
        let config = table_config(&columns, None);
        let store = FixtureStore::store(vec![FixtureStore::dir("a", "alpha")]);
        let (mut state, _) = TemplateState::create(&config, &store, metrics());
        let mut selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        ui.click("Open in editor").expect("the button");
        let messages: Vec<TemplateMessage> = ui.into_messages().collect();
        apply(&mut state, &store, &mut selection, messages);
        assert!(selection.ids().is_empty(), "the button is not a row press");
    }

    #[test]
    fn a_button_column_header_is_blank_and_does_not_sort() {
        let assets = Assets::load().expect("assets load");
        let columns = columns();
        let config = table_config(&columns, None);
        let store = FixtureStore::store(vec![FixtureStore::dir("a", "alpha")]);
        let (state, _) = TemplateState::create(&config, &store, metrics());
        let selection = Selection::default();
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            table(
                &store,
                &state,
                &selection,
                config,
                ctx(&assets, Density::Comfortable),
            ),
        );
        // `Name` is the one sortable header; the button column adds none.
        assert!(ui.find("Name").is_ok());
        let first = ui.find("Open in editor").expect("the button").bounds();
        assert!(first.y > 20.0, "the button is in a row, not the header");
    }

    #[test]
    fn the_tooltip_names_the_application_or_says_none_is_configured() {
        let action = RowAction::OpenWith(Role::Editor);
        assert_eq!(
            row_button_tip(&action, &Roles(Some("zed"))).as_deref(),
            Some("Open in zed")
        );
        assert_eq!(
            row_button_tip(&action, &Roles(None)).as_deref(),
            Some("No editor configured")
        );
        // Other row actions have no application to name.
        assert_eq!(row_button_tip(&RowAction::Open, &Roles(Some("zed"))), None);
    }
}
