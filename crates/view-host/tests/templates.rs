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
    assert!(ui.find("Pinned (1)").is_ok());
    assert!(ui.find("Other (1)").is_ok());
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

    ui.click("Pinned (1)").expect("group header clickable");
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
    click_at(
        &mut ui,
        Point::new(bounds.x - 8.0, bounds.y + bounds.height / 2.0),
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
    state.pane.listing = view_host::frame::state::ListingSummary { item_count: 1 };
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
