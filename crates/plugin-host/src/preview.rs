//! The Preview_Worker: a throwaway worker for `validate_plugin`,
//! `preview_render` and `test_scraper` (Requirement 12.7).
//!
//! It loads a prepared Draft, runs one job, sends `Shutdown` and exits. It is
//! never offered, never scored and never part of a Location_Session. At most
//! one runs at a time; a second job waits in a queue.

use std::time::Duration;

use crate::Runtime;
use crate::bridge::DataUpdate;
use crate::diagnostics::{Diagnostic, Severity};
use crate::discovery::PreparedPlugin;
use crate::error::RuntimeError;
use crate::location::{LocationEvent, PreviewInputs};
use crate::manifest::PluginId;
use crate::protocol::{
    Envelope, InitRequest, MatchesRequest, Message, RenderRequest, Reply, Request, Response,
    ScrapeBatch, Seq, Slot,
};
use crate::scrape::{ScrapeItem, ScrapeOutcome, ScrapedValue};
use crate::view::{ViewAddress, ViewId};
use crate::worker::{self, SpawnOptions};

/// The most entries a Preview_Worker receives.
pub const MAX_ENTRIES: usize = 5_000;

/// The wall deadline of one preview job.
pub const PREVIEW_DEADLINE: Duration = Duration::from_secs(10);

/// The identity of one queued or running preview job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PreviewTicket(u64);

impl PreviewTicket {
    /// The ticket's number.
    pub fn get(self) -> u64 {
        self.0
    }
}

/// What a Preview_Worker runs.
#[derive(Clone, Debug)]
pub enum PreviewJob {
    /// Compile every file, check literal requires, load and check the view
    /// contract (Requirement 5.1).
    Validate {
        /// The Draft's files as `(path, text)`.
        files: Vec<(String, String)>,
    },
    /// `matches`, `init` and `render` of one view against the current Location.
    Render {
        /// The view to render.
        view: ViewId,
    },
    /// `wants` and `run` on at most ten entries of the current Location.
    Scrape {
        /// The entries to test.
        entries: Vec<crate::session::SessionId>,
    },
}

/// One entry of a scraper test.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrapeProbe {
    /// The entry tested.
    pub id: crate::session::SessionId,
    /// What `wants` answered, when it ran.
    pub wants: Option<bool>,
    /// The validated fields as `(name, text)`.
    pub fields: Vec<(String, String)>,
    /// The dropped fields as `(name, reason)`.
    pub dropped: Vec<(String, String)>,
    /// The diagnostics of the probe.
    pub diagnostics: Vec<Diagnostic>,
    /// How long `run` took.
    pub millis: u64,
}

/// What a preview job produced.
#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum PreviewOutcome {
    /// The draft compiled and loaded.
    Validated {
        /// The load diagnostics.
        diagnostics: Vec<Diagnostic>,
    },
    /// One view rendered.
    Rendered {
        /// The normalised `matches` score.
        score: f64,
        /// The converted definition.
        node: view_model::node::ViewNode,
        /// How many entries the render received.
        shown: usize,
        /// The count the render was cut at, when it was.
        cut_at: Option<usize>,
        /// The diagnostics of the render.
        diagnostics: Vec<Diagnostic>,
    },
    /// The scraper ran on the chosen entries.
    Scraped {
        /// One probe per entry.
        entries: Vec<ScrapeProbe>,
        /// The diagnostics of the run.
        diagnostics: Vec<Diagnostic>,
    },
    /// The job failed in `phase`.
    Failed {
        /// The phase that failed.
        phase: crate::budget::Phase,
        /// The diagnostics.
        diagnostics: Vec<Diagnostic>,
    },
}

/// One running preview worker.
pub(crate) struct PreviewRun {
    pub(crate) plugin: PluginId,
    /// The Permissions the previewed plugin declares.
    pub(crate) declared: std::collections::BTreeSet<crate::permissions::Permission>,
    pub(crate) job: PreviewJob,
    pub(crate) worker: crate::runtime::Worker,
    pub(crate) stage: PreviewStage,
    pub(crate) seq: Seq,
    pub(crate) instance: crate::instance::ViewInstanceId,
    pub(crate) address: Option<ViewAddress>,
    pub(crate) score: f64,
    pub(crate) inputs: Option<PreviewInputs>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PreviewStage {
    Loading,
    Matching,
    Initialising,
    Rendering,
    Scraping,
}

impl Runtime {
    /// Starts a Preview_Worker for `plugin` and runs `job`.
    ///
    /// The outcome arrives as `LocationEvent::PreviewDone`.
    pub fn preview(
        &mut self,
        plugin: PreparedPlugin,
        job: PreviewJob,
    ) -> Result<PreviewTicket, RuntimeError> {
        self.next_preview += 1;
        let ticket = PreviewTicket(self.next_preview);
        if !self.previews.is_empty() {
            self.preview_queue.push_back((ticket, plugin, job));
        } else {
            self.spawn_preview(ticket, plugin, job)?;
        }
        Ok(ticket)
    }

    fn spawn_preview(
        &mut self,
        ticket: PreviewTicket,
        plugin: PreparedPlugin,
        job: PreviewJob,
    ) -> Result<(), RuntimeError> {
        let id = plugin.manifest.id().clone();
        let dir = plugin.dir.clone();
        let entry = plugin.manifest.entry().to_owned();
        let declared = plugin.manifest.permissions().clone();
        let generation = self.generation_for(&id, Slot::Preview);
        let (sender, join) = worker::spawn(
            id.clone(),
            dir,
            entry,
            std::sync::Arc::clone(&self.shared),
            self.responses.clone(),
            SpawnOptions {
                test: crate::runtime::test_config(&self.config, &id),
                generation,
                slot: Slot::Preview,
                permissions: crate::permissions::effective(&declared, &self.grants, &id),
            },
        )
        .map_err(|error| {
            crate::runtime::protocol(&id, format!("cannot spawn the preview worker: {error}"))
        })?;
        let inputs = self.preview_inputs();
        let address = match &job {
            PreviewJob::Render { view } => Some(ViewAddress::new(id.clone(), view.clone())),
            PreviewJob::Scrape { .. } | PreviewJob::Validate { .. } => None,
        };
        let instance = self.instances.issue();
        self.previews.insert(
            ticket,
            PreviewRun {
                plugin: id.clone(),
                declared,
                job,
                worker: crate::runtime::Worker {
                    sender,
                    join: Some(join),
                },
                stage: PreviewStage::Loading,
                seq: Seq::new(0),
                instance,
                address,
                score: 0.0,
                inputs,
            },
        );
        let seq = self.send_preview(&id, ticket, Request::Load)?;
        if let Some(run) = self.previews.get_mut(&ticket) {
            run.seq = seq;
        }
        self.watch_preview_deadline(ticket, id);
        Ok(())
    }

    fn generation_for(&self, plugin: &PluginId, slot: Slot) -> u64 {
        self.shared
            .generations
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(&(plugin.clone(), slot))
            .copied()
            .unwrap_or(0)
    }

    fn watch_preview_deadline(&self, ticket: PreviewTicket, plugin: PluginId) {
        let responses = self.responses.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PREVIEW_DEADLINE);
            let _ = responses.send(Response {
                plugin,
                slot: Slot::Preview,
                // Sequence zero is the deadline marker; a real request never
                // uses it.
                seq: Seq::new(0),
                result: Err(RuntimeError::Load {
                    plugin: PluginId::from_validated("preview".to_owned()),
                    message: "the preview job timed out".to_owned(),
                }),
            });
            let _ = ticket;
        });
    }

    fn send_preview(
        &mut self,
        plugin: &PluginId,
        ticket: PreviewTicket,
        request: Request,
    ) -> Result<Seq, RuntimeError> {
        let counter = self
            .seqs
            .entry((plugin.clone(), Slot::Preview))
            .or_insert(2_000_000_000);
        *counter += 1;
        let seq = Seq::new(*counter);
        let Some(run) = self.previews.get(&ticket) else {
            return Err(crate::runtime::protocol(
                plugin,
                "the preview is not running",
            ));
        };
        run.worker
            .sender
            .send(Message::Request(Envelope { seq, request }))
            .map_err(|_| crate::runtime::protocol(plugin, "the preview worker is not running"))?;
        Ok(seq)
    }

    /// Handles one response from a Preview_Worker.
    pub(crate) fn handle_preview_response(&mut self, response: &Response) -> Vec<LocationEvent> {
        let ticket = self
            .previews
            .iter()
            .find(|(_, run)| run.plugin == response.plugin && run.seq == response.seq)
            .map(|(ticket, _)| *ticket);
        let Some(ticket) = ticket else {
            return Vec::new();
        };
        let stage = self.previews.get(&ticket).map(|run| run.stage);
        let Ok(reply) = &response.result else {
            let error = response.result.as_ref().err().cloned();
            let diagnostics = error
                .into_iter()
                .map(|error| {
                    Diagnostic::for_plugin(
                        &response.plugin,
                        Some(crate::budget::Phase::Load),
                        Severity::Error,
                        error.to_string(),
                    )
                })
                .collect();
            return self.finish_preview(
                ticket,
                PreviewOutcome::Failed {
                    phase: crate::budget::Phase::Load,
                    diagnostics,
                },
            );
        };
        let Some(stage) = stage else {
            return Vec::new();
        };
        match (stage, reply) {
            (PreviewStage::Loading, Reply::Loaded) => self.preview_loaded(ticket),
            (PreviewStage::Matching, Reply::Scored(report)) => {
                let mut score = 0.0;
                let address = self
                    .previews
                    .get(&ticket)
                    .and_then(|run| run.address.clone());
                if let Some(address) = address {
                    score = report
                        .scores
                        .iter()
                        .find(|(candidate, _)| candidate == &address)
                        .map(|(_, score)| *score)
                        .unwrap_or(0.0);
                }
                if let Some(run) = self.previews.get_mut(&ticket) {
                    run.score = score;
                    run.stage = PreviewStage::Initialising;
                }
                self.send_preview_init(ticket)
            }
            (PreviewStage::Initialising, Reply::Initialised { .. }) => {
                let scrape = self
                    .previews
                    .get(&ticket)
                    .is_some_and(|run| matches!(run.job, PreviewJob::Scrape { .. }));
                if scrape {
                    self.send_preview_scrape(ticket)
                } else {
                    self.send_preview_render(ticket)
                }
            }
            (PreviewStage::Rendering, Reply::Rendered { node, .. }) => {
                let run = self.previews.get(&ticket);
                let Some(run) = run else {
                    return Vec::new();
                };
                let score = run.score;
                let total = run.inputs.as_ref().map_or(0, |inputs| inputs.entries.len());
                let shown = total.min(MAX_ENTRIES);
                let cut_at = (total > MAX_ENTRIES).then_some(MAX_ENTRIES);
                let node = node.clone();
                self.finish_preview(
                    ticket,
                    PreviewOutcome::Rendered {
                        score,
                        node,
                        shown,
                        cut_at,
                        diagnostics: self.diagnostics(&response.plugin).unwrap_or_default(),
                    },
                )
            }
            (PreviewStage::Scraping, Reply::Scraped(report)) => {
                let probes = report
                    .results
                    .iter()
                    .map(|result| ScrapeProbe {
                        id: result.id.clone(),
                        wants: result.wants,
                        fields: match &result.outcome {
                            ScrapeOutcome::Settled(fields) => fields
                                .iter()
                                .map(|(name, value)| (name.as_str().to_owned(), text_of(value)))
                                .collect(),
                            ScrapeOutcome::NotWanted | ScrapeOutcome::Failed => Vec::new(),
                        },
                        dropped: Vec::new(),
                        diagnostics: Vec::new(),
                        millis: 0,
                    })
                    .collect();
                self.finish_preview(
                    ticket,
                    PreviewOutcome::Scraped {
                        entries: probes,
                        diagnostics: self.diagnostics(&response.plugin).unwrap_or_default(),
                    },
                )
            }
            _ => self.finish_preview(
                ticket,
                PreviewOutcome::Failed {
                    phase: crate::budget::Phase::Render,
                    diagnostics: vec![Diagnostic::for_plugin(
                        &response.plugin,
                        Some(crate::budget::Phase::Render),
                        Severity::Error,
                        format!("the preview worker answered unexpectedly: {reply:?}"),
                    )],
                },
            ),
        }
    }

    fn preview_loaded(&mut self, ticket: PreviewTicket) -> Vec<LocationEvent> {
        let Some(run) = self.previews.get(&ticket) else {
            return Vec::new();
        };
        let plugin = run.plugin.clone();
        match run.job.clone() {
            PreviewJob::Validate { .. } => self.finish_preview(
                ticket,
                PreviewOutcome::Validated {
                    diagnostics: self.diagnostics(&plugin).unwrap_or_default(),
                },
            ),
            PreviewJob::Render { .. } => {
                let Some(inputs) = self.preview_inputs() else {
                    return self.finish_preview(
                        ticket,
                        PreviewOutcome::Failed {
                            phase: crate::budget::Phase::Matches,
                            diagnostics: Vec::new(),
                        },
                    );
                };
                let seq = {
                    let counter = self
                        .seqs
                        .entry((plugin.clone(), Slot::Preview))
                        .or_insert(2_000_000_000);
                    *counter += 1;
                    Seq::new(*counter)
                };
                let request = Request::Matches(MatchesRequest {
                    session: inputs.session,
                    location: inputs.location.clone(),
                    sample: inputs.sample.clone(),
                });
                if let Some(run) = self.previews.get_mut(&ticket) {
                    run.stage = PreviewStage::Matching;
                    run.seq = seq;
                    run.inputs = Some(inputs);
                    if let Err(error) = run
                        .worker
                        .sender
                        .send(Message::Request(Envelope { seq, request }))
                    {
                        return self.finish_preview(
                            ticket,
                            PreviewOutcome::Failed {
                                phase: crate::budget::Phase::Matches,
                                diagnostics: vec![Diagnostic::for_plugin(
                                    &plugin,
                                    Some(crate::budget::Phase::Matches),
                                    Severity::Error,
                                    error.to_string(),
                                )],
                            },
                        );
                    }
                }
                Vec::new()
            }
            PreviewJob::Scrape { .. } => self.send_preview_init(ticket),
        }
    }

    fn send_preview_init(&mut self, ticket: PreviewTicket) -> Vec<LocationEvent> {
        let Some(run) = self.previews.get(&ticket) else {
            return Vec::new();
        };
        let plugin = run.plugin.clone();
        let address = match &run.job {
            PreviewJob::Render { view } => Some(ViewAddress::new(plugin.clone(), view.clone())),
            PreviewJob::Scrape { .. } => self
                .shared
                .views
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .get(&plugin)
                .and_then(|views| views.first().map(|view| view.address.clone())),
            PreviewJob::Validate { .. } => None,
        };
        let (Some(inputs), Some(address)) = (run.inputs.clone(), address) else {
            return self.finish_preview(
                ticket,
                PreviewOutcome::Failed {
                    phase: crate::budget::Phase::Init,
                    diagnostics: Vec::new(),
                },
            );
        };
        let instance = run.instance;
        let seq = {
            let counter = self
                .seqs
                .entry((plugin.clone(), Slot::Preview))
                .or_insert(2_000_000_000);
            *counter += 1;
            Seq::new(*counter)
        };
        self.shared
            .live_instance
            .store(instance.get(), std::sync::atomic::Ordering::SeqCst);
        let request = Request::Init(InitRequest {
            instance,
            address: address.clone(),
            location: inputs.location.clone(),
            sample: inputs.sample.clone(),
        });
        if let Some(run) = self.previews.get_mut(&ticket) {
            run.stage = PreviewStage::Initialising;
            run.seq = seq;
            run.address = Some(address);
            run.inputs = Some(inputs);
            if let Err(error) = run
                .worker
                .sender
                .send(Message::Request(Envelope { seq, request }))
            {
                return self.finish_preview(
                    ticket,
                    PreviewOutcome::Failed {
                        phase: crate::budget::Phase::Init,
                        diagnostics: vec![Diagnostic::for_plugin(
                            &plugin,
                            Some(crate::budget::Phase::Init),
                            Severity::Error,
                            error.to_string(),
                        )],
                    },
                );
            }
        }
        Vec::new()
    }

    fn send_preview_scrape(&mut self, ticket: PreviewTicket) -> Vec<LocationEvent> {
        let Some(run) = self.previews.get(&ticket) else {
            return Vec::new();
        };
        let plugin = run.plugin.clone();
        let instance = run.instance;
        let PreviewJob::Scrape { entries } = &run.job else {
            return Vec::new();
        };
        let requested = entries.clone();
        let items: Vec<ScrapeItem> = run
            .inputs
            .as_ref()
            .map(|inputs| {
                inputs
                    .entries
                    .iter()
                    .filter(|(id, _)| requested.contains(id))
                    .map(|(id, record)| ScrapeItem {
                        id: id.clone(),
                        record: record.clone(),
                        wants: None,
                        cached: None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        if items.is_empty() {
            return self.finish_preview(
                ticket,
                PreviewOutcome::Scraped {
                    entries: Vec::new(),
                    diagnostics: Vec::new(),
                },
            );
        }
        let seq = {
            let counter = self
                .seqs
                .entry((plugin.clone(), Slot::Preview))
                .or_insert(2_000_000_000);
            *counter += 1;
            Seq::new(*counter)
        };
        let request = Request::Scrape(ScrapeBatch {
            instance,
            items,
            consecutive_failures: 0,
            runs_left: crate::limits::SCRAPE_MAX_ENTRIES,
        });
        if let Some(run) = self.previews.get_mut(&ticket) {
            run.stage = PreviewStage::Scraping;
            run.seq = seq;
            if let Err(error) = run
                .worker
                .sender
                .send(Message::Request(Envelope { seq, request }))
            {
                return self.finish_preview(
                    ticket,
                    PreviewOutcome::Failed {
                        phase: crate::budget::Phase::ScrapeRun,
                        diagnostics: vec![Diagnostic::for_plugin(
                            &plugin,
                            Some(crate::budget::Phase::ScrapeRun),
                            Severity::Error,
                            error.to_string(),
                        )],
                    },
                );
            }
        }
        Vec::new()
    }

    fn send_preview_render(&mut self, ticket: PreviewTicket) -> Vec<LocationEvent> {
        let Some(run) = self.previews.get(&ticket) else {
            return Vec::new();
        };
        let plugin = run.plugin.clone();
        let instance = run.instance;
        let inputs = run.inputs.clone();
        // Populate the worker's `data` before the first render.
        if let (Some(inputs_ref), Some(run)) = (inputs, self.previews.get(&ticket)) {
            let _ = run.worker.sender.send(Message::Data(DataUpdate::Snapshot(
                inputs_ref.snapshot.clone(),
            )));
        }
        let seq = {
            let counter = self
                .seqs
                .entry((plugin.clone(), Slot::Preview))
                .or_insert(2_000_000_000);
            *counter += 1;
            Seq::new(*counter)
        };
        if let Some(run) = self.previews.get_mut(&ticket) {
            run.stage = PreviewStage::Rendering;
            run.seq = seq;
            if let Err(error) = run.worker.sender.send(Message::Request(Envelope {
                seq,
                request: Request::Render(RenderRequest { instance }),
            })) {
                return self.finish_preview(
                    ticket,
                    PreviewOutcome::Failed {
                        phase: crate::budget::Phase::Render,
                        diagnostics: vec![Diagnostic::for_plugin(
                            &plugin,
                            Some(crate::budget::Phase::Render),
                            Severity::Error,
                            error.to_string(),
                        )],
                    },
                );
            }
        }
        Vec::new()
    }

    fn finish_preview(
        &mut self,
        ticket: PreviewTicket,
        outcome: PreviewOutcome,
    ) -> Vec<LocationEvent> {
        if let Some(mut run) = self.previews.remove(&ticket) {
            let counter = self
                .seqs
                .entry((run.plugin.clone(), Slot::Preview))
                .or_insert(2_000_000_000);
            *counter += 1;
            let _ = run.worker.sender.send(Message::Request(Envelope {
                seq: Seq::new(*counter),
                request: Request::Shutdown,
            }));
            if let Some(join) = run.worker.join.take() {
                self.retired.push(crate::runtime::RetiredWorker {
                    plugin: run.plugin.clone(),
                    join,
                });
            }
        }
        let events = vec![LocationEvent::PreviewDone { ticket, outcome }];
        self.shared
            .live_instance
            .store(0, std::sync::atomic::Ordering::SeqCst);
        if let Some((next, plugin, job)) = self.preview_queue.pop_front()
            && let Err(error) = self.spawn_preview(next, plugin, job)
        {
            let _ = error;
        }
        events
    }
}

fn text_of(value: &ScrapedValue) -> String {
    match value {
        ScrapedValue::Text(text) => text.clone(),
        ScrapedValue::Integer(number) | ScrapedValue::Time(number) => number.to_string(),
        ScrapedValue::Number(number) => number.to_string(),
        ScrapedValue::Bool(value) => value.to_string(),
        ScrapedValue::List(items) => items.join(", "),
        ScrapedValue::File(id) => id.as_str().to_owned(),
    }
}
