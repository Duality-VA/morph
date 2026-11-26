//! Run the frame on a fake folder tree:
//! `cargo run -p view-host --example frame`.

use std::collections::BTreeMap;

use iced::{Element, Font, Subscription, Task};
use view_model::filter::name_matches;
use view_model::palette::ThemeMode;

use view_host::frame::message::{
    Effect, FrameMessage, HostRequest, HostUpdate, NavKind, NavTarget,
};
use view_host::frame::state::{
    DisplaySettings, FrameState, ListingSummary, Location, LocationPath, Place, PlaceKind,
    Writability,
};
use view_host::{Assets, INTER_BOLD, INTER_REGULAR};

fn home_path() -> LocationPath {
    let style = LocationPath::host_style();
    let (root, segments) = if style == view_host::frame::state::PathStyle::Windows {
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
        root: if LocationPath::host_style() == view_host::frame::state::PathStyle::Windows {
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

struct Example {
    frame: FrameState,
    assets: Assets,
    folders: BTreeMap<String, Vec<String>>,
    locations: BTreeMap<String, LocationPath>,
    history: Vec<LocationPath>,
    history_index: usize,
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
        frame.pane.listing = ListingSummary { item_count: 4 };

        let mut example = Self {
            frame,
            assets,
            folders: BTreeMap::new(),
            locations: BTreeMap::new(),
            history: vec![home.clone()],
            history_index: 0,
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
        example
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
        ListingSummary { item_count }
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

    fn handle_request(&mut self, request: &HostRequest, updates: &mut Vec<HostUpdate>) {
        match request {
            HostRequest::Navigate(target) => self.navigate(target, updates),
            HostRequest::Refresh
            | HostRequest::FilterChanged(_)
            | HostRequest::ShowHiddenChanged(_) => self.refresh_listing(updates),
            _ => println!("frame request: {request:?}"),
        }
    }

    fn update(&mut self, message: FrameMessage) -> Task<FrameMessage> {
        let effects = view_host::reduce(&mut self.frame, message);
        let mut updates = Vec::new();

        for effect in &effects {
            if let Effect::Request(request) = effect {
                self.handle_request(request, &mut updates);
            }
        }
        for update in updates {
            let _ = view_host::reduce(&mut self.frame, FrameMessage::Host(update));
        }

        view_host::run_effects(effects)
    }

    fn view(&self) -> Element<'_, FrameMessage> {
        let muted = view_host::color(
            self.palette()
                .get(view_model::tokens::ColorToken::TextMuted),
        );
        let name = self
            .frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.display_string())
            .unwrap_or_else(|| "No location".to_owned());
        let placeholder = iced::widget::column![
            iced::widget::text(name).size(15).color(muted),
            iced::widget::text(format!("{} items", self.frame.pane.listing.item_count))
                .size(13)
                .color(muted),
        ]
        .spacing(4)
        .padding(8)
        .into();

        view_host::view(&self.frame, &self.assets, placeholder, |message| message)
    }

    fn theme(&self) -> iced::Theme {
        let mode = self.frame.settings.theme.resolve(self.frame.system_mode);
        view_host::theme::iced_theme(&self.palette(), mode)
    }

    fn subscription(&self) -> Subscription<FrameMessage> {
        view_host::subscription(&self.frame)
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
        move || (Example::new(assets.clone()), view_host::system_theme()),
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
