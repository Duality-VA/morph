//! Action delivery and routing (`plugin.md` §10.2, design S12).
//!
//! Every check runs on the Caller's thread and never runs Lua. The order is the
//! one of Requirement 16.9, and [`decide`] is the pure form the property test
//! drives.

use engine_core::EntryKind;
use view_model::action::{Action, ActionRoute, HostAction};

use crate::convert::action::ACTION_SIZE_LIMIT;
use crate::diagnostics::Severity;
use crate::error::RuntimeError;
use crate::instance::ViewInstanceId;
use crate::location::LocationEvent;
use crate::protocol::Seq;
use crate::runtime::{Runtime, protocol};
use crate::session::SessionId;

/// What `deliver_action` did, plus the events it caused.
#[derive(Debug)]
pub struct Delivery {
    /// The outcome the Caller sees.
    pub outcome: ActionOutcome,
    /// Events produced by a Host_Action.
    pub events: Vec<LocationEvent>,
}

/// Where one delivered action went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActionOutcome {
    /// A Host_Action was handled.
    Host,
    /// An `Update` Request was sent.
    QueuedForUpdate,
    /// The action was dropped.
    Dropped(DropReason),
}

/// Why an action was dropped.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropReason {
    /// An ended instance or an old Render_Id.
    Stale,
    /// The Action_Size is over 4,096 bytes.
    TooLarge {
        /// The measured size.
        size: usize,
    },
    /// `Action::route` rejected the action.
    Rejected {
        /// The route's reason.
        reason: String,
    },
    /// `host.open` named no entry in the session.
    UnknownEntry,
    /// A host action named a hidden entry while the toggle was off.
    HiddenEntry,
    /// `host.open_with` named something other than a file or folder.
    NotFileOrFolder,
    /// The view defines no `update`.
    NoUpdate,
    /// Data_Withheld holds.
    DataWithheld,
}

/// The inputs of the delivery decision.
pub(crate) struct DeliveryInput<'a> {
    pub(crate) instance_valid: bool,
    pub(crate) failed: bool,
    pub(crate) render_matches: bool,
    pub(crate) size: usize,
    pub(crate) route: &'a ActionRoute,
    pub(crate) in_session: bool,
    pub(crate) entry_is_file_or_folder: bool,
    pub(crate) has_update: bool,
    pub(crate) withheld: bool,
}

/// The decision for one delivery, before any effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Decision {
    Stale,
    Failed,
    TooLarge,
    HostOpen,
    HostSelect,
    HostOpenUri,
    HostOpenWith,
    Rejected,
    UnknownEntry,
    NotFileOrFolder,
    NoUpdate,
    Withheld,
    Update,
}

/// Applies the checks of Requirement 16.9 in order.
pub(crate) fn decide(input: &DeliveryInput<'_>) -> Decision {
    if !input.instance_valid {
        return Decision::Stale;
    }
    if input.failed {
        return Decision::Failed;
    }
    if !input.render_matches {
        return Decision::Stale;
    }
    if input.size > ACTION_SIZE_LIMIT {
        return Decision::TooLarge;
    }
    match input.route {
        ActionRoute::Host(HostAction::Open { .. }) => {
            if input.in_session {
                Decision::HostOpen
            } else {
                Decision::UnknownEntry
            }
        }
        ActionRoute::Host(HostAction::Select { .. }) => Decision::HostSelect,
        ActionRoute::Host(HostAction::OpenUri { .. }) => Decision::HostOpenUri,
        ActionRoute::Host(HostAction::OpenWith { .. }) => {
            if !input.in_session {
                Decision::UnknownEntry
            } else if !input.entry_is_file_or_folder {
                Decision::NotFileOrFolder
            } else {
                Decision::HostOpenWith
            }
        }
        ActionRoute::Rejected { .. } => Decision::Rejected,
        ActionRoute::Plugin => {
            if input.withheld {
                Decision::Withheld
            } else if input.has_update {
                Decision::Update
            } else {
                Decision::NoUpdate
            }
        }
    }
}

impl Runtime {
    /// Routes one action from a rendered widget (Requirement 16).
    pub fn deliver_action(
        &mut self,
        instance: ViewInstanceId,
        render_id: Seq,
        action: view_model::action::Action,
    ) -> Result<Delivery, RuntimeError> {
        let (instance_valid, failed, render_matches, address) =
            match self.location.instance.as_ref() {
                Some(state) if state.id == instance => (
                    true,
                    state.is_failed(),
                    state.render.last_reported == Some(render_id),
                    state.address.clone(),
                ),
                _ => {
                    return Ok(Delivery {
                        outcome: ActionOutcome::Dropped(DropReason::Stale),
                        events: Vec::new(),
                    });
                }
            };
        let session_id = self.session_id().ok_or_else(|| {
            protocol(
                &crate::manifest::PluginId::from_validated("runtime".to_owned()),
                "no Location_Session is open",
            )
        })?;
        let plugin = self.active_plugin_id().ok_or_else(|| {
            protocol(
                &crate::manifest::PluginId::from_validated("runtime".to_owned()),
                "no active plugin",
            )
        })?;

        let size = crate::convert::action::action_size(&action);
        let route = action.route();
        let hidden = match &route {
            ActionRoute::Host(HostAction::Open { id }) => {
                self.hidden_id(&SessionId::from(id.clone()))
            }
            ActionRoute::Host(HostAction::Select { ids }) => ids
                .iter()
                .any(|id| self.hidden_id(&SessionId::from(id.clone()))),
            ActionRoute::Host(HostAction::OpenWith { id, .. }) => {
                self.hidden_id(&SessionId::from(id.clone()))
            }
            _ => false,
        };
        if hidden {
            self.warn_action(
                &action,
                format!(
                    "`{}` names a hidden entry; it was not delivered",
                    action.action_type()
                ),
            );
            return Ok(Delivery {
                outcome: ActionOutcome::Dropped(DropReason::HiddenEntry),
                events: Vec::new(),
            });
        }
        let in_session = match &route {
            ActionRoute::Host(HostAction::Open { id }) => {
                self.session_contains_id(&SessionId::from(id.clone()))
            }
            ActionRoute::Host(HostAction::OpenWith { id, .. }) => {
                let id = SessionId::from(id.clone());
                self.session_contains_id(&id) || self.is_location_id(&id)
            }
            _ => false,
        };
        let entry_is_file_or_folder = match &route {
            ActionRoute::Host(HostAction::OpenWith { id, .. }) => self
                .resolve_open_target(&SessionId::from(id.clone()))
                .is_some_and(|target| {
                    matches!(target.kind, EntryKind::File | EntryKind::Directory)
                }),
            _ => false,
        };
        let has_update = self
            .shared
            .updatable
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(&address);
        let input = DeliveryInput {
            instance_valid,
            failed,
            render_matches,
            size,
            route: &route,
            in_session,
            entry_is_file_or_folder,
            has_update,
            withheld: self.location.withheld,
        };
        match decide(&input) {
            Decision::Stale => Ok(Delivery {
                outcome: ActionOutcome::Dropped(DropReason::Stale),
                events: Vec::new(),
            }),
            Decision::Failed => Err(protocol(
                &crate::manifest::PluginId::from_validated("runtime".to_owned()),
                format!("view instance {} failed", instance.get()),
            )),
            Decision::TooLarge => {
                self.warn_action(&action, format!("action is {size} bytes; dropped"));
                Ok(Delivery {
                    outcome: ActionOutcome::Dropped(DropReason::TooLarge { size }),
                    events: Vec::new(),
                })
            }
            Decision::HostOpen => {
                let ActionRoute::Host(HostAction::Open { id }) = &route else {
                    unreachable!("decide returned HostOpen");
                };
                Ok(Delivery {
                    outcome: ActionOutcome::Host,
                    events: vec![LocationEvent::OpenRequested {
                        session: session_id,
                        instance,
                        id: SessionId::from(id.clone()),
                    }],
                })
            }
            Decision::HostSelect => {
                let ActionRoute::Host(HostAction::Select { ids }) = &route else {
                    unreachable!("decide returned HostSelect");
                };
                let ids: Vec<SessionId> = ids.iter().cloned().map(SessionId::from).collect();
                let mut events = self.set_selection(&ids)?;
                for event in &mut events {
                    if let LocationEvent::SelectionChanged { instance: slot, .. } = event {
                        *slot = Some(instance);
                    }
                }
                Ok(Delivery {
                    outcome: ActionOutcome::Host,
                    events,
                })
            }
            Decision::HostOpenUri => {
                let ActionRoute::Host(HostAction::OpenUri { uri }) = &route else {
                    unreachable!("decide returned HostOpenUri");
                };
                Ok(Delivery {
                    outcome: ActionOutcome::Host,
                    events: vec![LocationEvent::OpenUriRequested {
                        session: session_id,
                        instance,
                        plugin: plugin.clone(),
                        uri: uri.clone(),
                    }],
                })
            }
            Decision::HostOpenWith => {
                let ActionRoute::Host(HostAction::OpenWith { id, role }) = &route else {
                    unreachable!("decide returned HostOpenWith");
                };
                Ok(Delivery {
                    outcome: ActionOutcome::Host,
                    events: vec![LocationEvent::OpenWithRequested {
                        session: session_id,
                        instance,
                        plugin: plugin.clone(),
                        id: SessionId::from(id.clone()),
                        role: *role,
                    }],
                })
            }
            Decision::Rejected => {
                let ActionRoute::Rejected { reason } = &route else {
                    unreachable!("decide returned Rejected");
                };
                self.warn_action(&action, reason.clone());
                Ok(Delivery {
                    outcome: ActionOutcome::Dropped(DropReason::Rejected {
                        reason: reason.clone(),
                    }),
                    events: Vec::new(),
                })
            }
            Decision::UnknownEntry => {
                self.warn_action(
                    &action,
                    "the action names no entry in this location".to_owned(),
                );
                Ok(Delivery {
                    outcome: ActionOutcome::Dropped(DropReason::UnknownEntry),
                    events: Vec::new(),
                })
            }
            Decision::NotFileOrFolder => {
                self.warn_action(
                    &action,
                    "`host.open_with` names something other than a file or folder".to_owned(),
                );
                Ok(Delivery {
                    outcome: ActionOutcome::Dropped(DropReason::NotFileOrFolder),
                    events: Vec::new(),
                })
            }
            Decision::NoUpdate => {
                let log_now = self
                    .location
                    .instance
                    .as_mut()
                    .map(|state| !std::mem::replace(&mut state.no_update_logged, true))
                    .unwrap_or(false);
                if log_now && let Some(plugin) = self.active_plugin_id() {
                    crate::runtime::record(
                        &self.shared,
                        &plugin,
                        Severity::Info,
                        format!(
                            "the view has no `update`; action {:?} was dropped",
                            action.action_type()
                        ),
                    );
                }
                Ok(Delivery {
                    outcome: ActionOutcome::Dropped(DropReason::NoUpdate),
                    events: Vec::new(),
                })
            }
            Decision::Withheld => Ok(Delivery {
                outcome: ActionOutcome::Dropped(DropReason::DataWithheld),
                events: Vec::new(),
            }),
            Decision::Update => match self.send_update(instance, action.clone()) {
                Some(_) => Ok(Delivery {
                    outcome: ActionOutcome::QueuedForUpdate,
                    events: Vec::new(),
                }),
                None => {
                    // The checks accepted the action, but the Update Request
                    // could not be sent, so the action was lost. None of the
                    // documented drop reasons covers a lost action, so the
                    // call refuses with `RuntimeError::Protocol` instead of
                    // reporting a drop (R25.3's outcome list stays exact).
                    Err(protocol(
                        &crate::manifest::PluginId::from_validated("runtime".to_owned()),
                        format!(
                            "the Update Request for view instance {} could not be sent; the action was lost",
                            instance.get()
                        ),
                    ))
                }
            },
        }
    }

    fn warn_action(&self, action: &Action, message: String) {
        if let Some(plugin) = self.active_plugin_id() {
            crate::runtime::record(
                &self.shared,
                &plugin,
                Severity::Warning,
                format!("action {:?}: {message}", action.action_type()),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use proptest::prelude::*;
    use view_model::action::{ActionKey, ActionValue};

    use super::*;

    fn action(action_type: &str) -> Action {
        let mut fields = BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String(action_type.to_owned()),
        );
        Action::new(fields).expect("valid action")
    }

    fn input<'a>(
        route: &'a ActionRoute,
        instance_valid: bool,
        render_matches: bool,
        size: usize,
        in_session: bool,
        has_update: bool,
        withheld: bool,
    ) -> DeliveryInput<'a> {
        DeliveryInput {
            instance_valid,
            failed: false,
            render_matches,
            size,
            route,
            in_session,
            entry_is_file_or_folder: true,
            has_update,
            withheld,
        }
    }

    #[test]
    fn checks_run_in_the_documented_order() {
        let route = ActionRoute::Plugin;
        assert_eq!(
            decide(&input(&route, false, false, 9_000, false, false, false)),
            Decision::Stale
        );
        assert_eq!(
            decide(&input(&route, true, false, 9_000, false, false, false)),
            Decision::Stale
        );
        assert_eq!(
            decide(&input(&route, true, true, 9_000, false, false, false)),
            Decision::TooLarge
        );
        assert_eq!(
            decide(&input(&route, true, true, 1, false, true, true)),
            Decision::Withheld
        );
        assert_eq!(
            decide(&input(&route, true, true, 1, false, false, false)),
            Decision::NoUpdate
        );
    }

    #[test]
    fn host_actions_take_their_own_decisions() {
        let open = ActionRoute::Host(HostAction::Open {
            id: view_model::action::SessionId::new("e1"),
        });
        assert_eq!(
            decide(&input(&open, true, true, 1, true, false, false)),
            Decision::HostOpen
        );
        assert_eq!(
            decide(&input(&open, true, true, 1, false, false, false)),
            Decision::UnknownEntry
        );
        let select = ActionRoute::Host(HostAction::Select { ids: Vec::new() });
        assert_eq!(
            decide(&input(&select, true, true, 1, false, false, false)),
            Decision::HostSelect
        );
        let rejected = ActionRoute::Rejected {
            reason: "unknown host action".to_owned(),
        };
        assert_eq!(
            decide(&input(&rejected, true, true, 1, false, false, false)),
            Decision::Rejected
        );
    }

    // Feature: plugin-render-actions-scrapers, Property 5: Every delivered action has exactly one destination
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn every_delivery_gets_exactly_one_decision(
            host in any::<bool>(),
            action_type in "[a-z.]{1,10}",
            instance_valid in any::<bool>(),
            render_matches in any::<bool>(),
            size in 0_usize..8_000,
            in_session in any::<bool>(),
            has_update in any::<bool>(),
            withheld in any::<bool>(),
        ) {
            // The generated type decides the route: a `host.` name that is
            // neither `host.open` with an id nor `host.select` with ids is
            // rejected, and anything else is a plugin action.
            let route = if host {
                ActionRoute::Host(HostAction::Open {
                    id: view_model::action::SessionId::new("e1"),
                })
            } else {
                action(&action_type).route()
            };
            let is_host_table = matches!(route, ActionRoute::Host(_));
            let decision = decide(&input(
                &route,
                instance_valid,
                render_matches,
                size,
                in_session,
                has_update,
                withheld,
            ));
            // Exactly one destination is structurally guaranteed: `decide` is a
            // single match. The rules we can inspect:
            if size > ACTION_SIZE_LIMIT && instance_valid && render_matches {
                prop_assert_eq!(decision, Decision::TooLarge);
            }
            // A Host_Action never reaches `update`; only a Plugin action does.
            prop_assert!(
                decision != Decision::Update || matches!(route, ActionRoute::Plugin),
                "a host or rejected action reached update"
            );
            if is_host_table {
                prop_assert_ne!(decision, Decision::Update);
            }
            if !host {
                if action_type.starts_with("host.") {
                    // An unknown or incomplete host action is rejected.
                    if instance_valid && render_matches && size <= ACTION_SIZE_LIMIT {
                        prop_assert_eq!(decision, Decision::Rejected);
                    }
                } else if instance_valid
                    && render_matches
                    && size <= ACTION_SIZE_LIMIT
                    && has_update
                    && !withheld
                {
                    // A plugin action with every check passed is queued.
                    prop_assert_eq!(decision, Decision::Update);
                }
            }
        }
    }
}
