//! Ignored release checks for the 10,000-entry templates (Requirements 19.2, 19.3).

use std::hint::black_box;
use std::time::{Duration, Instant};

use iced::advanced::renderer::Headless;
use iced::mouse;
use iced_test::futures::futures::executor::block_on;
use iced_test::renderer::Renderer;
use iced_test::runtime::user_interface;
use view_model::field::FieldRef;
use view_model::format::FixedOffset;
use view_model::selection::Selection;
use view_model::template::{GridSpec, SortSpec, TableSpec, TileSize};
use view_model::tokens::{Density, FontScale};

use view_host::Assets;
use view_host::frame::state::FocusRegion;
use view_host::template::{
    EntryStore, FixtureStore, RenderCtx, TemplateConfig, TemplateKind, TemplateMetrics,
    TemplateState, ViewportReport,
};

fn store() -> EntryStore {
    FixtureStore::store(
        (0..10_000)
            .map(|index| {
                let mut entry = FixtureStore::file(&index.to_string(), &format!("file{index}"));
                entry.size = Some(index as u64);
                entry
            })
            .collect(),
    )
}

fn metrics(tile: Option<TileSize>) -> TemplateMetrics {
    TemplateMetrics::new(Density::Comfortable, tile)
}

fn viewport() -> ViewportReport {
    ViewportReport {
        epoch: 0,
        y: 0.0,
        width: 900.0,
        height: 560.0,
    }
}

#[test]
#[ignore = "release-only performance budget, run with cargo nextest run -p view-host --release --run-ignored all"]
fn display_order_10000_under_budget() {
    let store = store();
    let columns = TableSpec::default_columns();
    let config = TemplateConfig {
        kind: TemplateKind::Table,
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

    let mut durations = Vec::with_capacity(20);
    for _ in 0..20 {
        let start = Instant::now();
        let (state, _) = TemplateState::create(&config, &store, metrics(None));
        black_box(&state);
        durations.push(start.elapsed());
    }
    durations.sort();
    let median = durations[durations.len() / 2];
    eprintln!("median Display_Order for 10,000 entries: {median:?}");
    assert!(
        median <= Duration::from_millis(8),
        "median {median:?} exceeds the 8 ms budget"
    );
}

#[test]
#[ignore = "release-only performance budget, run with cargo nextest run -p view-host --release --run-ignored all"]
fn scroll_frame_10000_under_budget() {
    let assets = Assets::load().expect("assets");
    let store = store();
    let columns = TableSpec::default_columns();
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
    let sort = SortSpec {
        by: FieldRef::Name,
        dir: view_model::template::SortDir::Asc,
    };
    let selection = Selection::default();
    let identity = |message: view_host::template::TemplateMessage| message;
    let mut renderer = block_on(Renderer::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless renderer");

    let mut durations = Vec::with_capacity(60);
    for (kind, grid) in [
        (TemplateKind::Table, None),
        (TemplateKind::Tree, None),
        (TemplateKind::Grid, Some(&grid)),
    ] {
        let config = TemplateConfig {
            kind,
            columns: &columns,
            grid,
            cards: None,
            sort: Some(&sort),
            groups: None,
            folders_first: true,
            group_by: None,
            summary: &[],
            now_ms: 0,
            scraping: false,
        };
        let (mut state, _) = TemplateState::create(&config, &store, metrics(grid.map(|g| g.tile)));
        state.update(
            view_host::template::TemplateMessage::Viewport(viewport()),
            &store,
            &selection,
            false,
        );
        let ctx = RenderCtx {
            assets: &assets,
            palette: assets.light,
            density: Density::Comfortable,
            scale: FontScale::DEFAULT,
            zone: FixedOffset::UTC,
            focus: FocusRegion::ViewArea,
            captures_input: false,
            now_ms: 0,
            scraping: false,
            thumbs: &view_host::template::NO_THUMBS,
            roles: &view_host::template::NoRoles,
        };

        let mut cache = user_interface::Cache::default();
        for offset in [0.0, 1_000.0, 5_000.0] {
            state.update(
                view_host::template::TemplateMessage::Viewport(ViewportReport {
                    y: offset,
                    ..viewport()
                }),
                &store,
                &selection,
                false,
            );
            let element =
                view_host::template::render(&store, &state, &selection, config, ctx, &identity);
            let start = Instant::now();
            let mut ui = user_interface::UserInterface::build(
                element,
                iced::Size::new(900.0, 560.0),
                cache,
                &mut renderer,
            );
            ui.draw(
                &mut renderer,
                &iced::Theme::Light,
                &iced::advanced::renderer::Style::default(),
                mouse::Cursor::Unavailable,
            );
            black_box(&ui);
            durations.push(start.elapsed());
            cache = ui.into_cache();
        }
    }

    durations.sort();
    let median = durations[durations.len() / 2];
    eprintln!("median template scroll frame for 10,000 entries: {median:?}");
    assert!(
        median <= Duration::from_millis(16),
        "median {median:?} exceeds the 16 ms budget"
    );
}
