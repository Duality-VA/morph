//! Actions a view can emit and their routing.

use std::collections::BTreeMap;

/// Host-issued session id of an entry (`plugin.md` §7.1). Opaque; never a path.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SessionId(String);

impl SessionId {
    /// Wraps an opaque session id.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The id as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A Lua table key: an integer or a string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionKey {
    /// An integer key, normally a 1-based table index.
    Index(i64),
    /// A string key.
    Name(String),
}

/// A Lua value allowed in an action (`plugin.md` §10.2).
#[derive(Debug, Clone, PartialEq)]
pub enum ActionValue {
    /// A boolean.
    Bool(bool),
    /// An integer.
    Integer(i64),
    /// A floating-point number.
    Number(f64),
    /// A string.
    String(String),
    /// A nested table.
    Table(BTreeMap<ActionKey, ActionValue>),
}

/// A plain action table with a non-empty string `type`.
#[derive(Debug, Clone, PartialEq)]
pub struct Action {
    fields: BTreeMap<ActionKey, ActionValue>,
}

impl Action {
    /// Builds an action, rejecting a missing, empty or non-string `type`.
    pub fn new(fields: BTreeMap<ActionKey, ActionValue>) -> Result<Self, ActionError> {
        match fields.get(&ActionKey::Name("type".to_owned())) {
            Some(ActionValue::String(value)) if !value.is_empty() => Ok(Self { fields }),
            _ => Err(ActionError::MissingType),
        }
    }

    /// The action's non-empty `type`.
    pub fn action_type(&self) -> &str {
        match self.fields.get(&ActionKey::Name("type".to_owned())) {
            Some(ActionValue::String(value)) => value,
            _ => "",
        }
    }

    /// The action's fields.
    pub fn fields(&self) -> &BTreeMap<ActionKey, ActionValue> {
        &self.fields
    }

    /// A copy with the `value` field set.
    pub fn with_value(&self, value: ActionValue) -> Self {
        let mut fields = self.fields.clone();
        fields.insert(ActionKey::Name("value".to_owned()), value);
        Self { fields }
    }

    /// Builds `{ type = "host.open", id = ... }`.
    pub fn open(id: SessionId) -> Self {
        let mut fields = BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String("host.open".to_owned()),
        );
        fields.insert(
            ActionKey::Name("id".to_owned()),
            ActionValue::String(id.as_str().to_owned()),
        );
        Self { fields }
    }

    /// Builds `{ type = "host.select", ids = { ... } }` in table order.
    pub fn select(ids: impl IntoIterator<Item = SessionId>) -> Self {
        let mut table = BTreeMap::new();
        for (position, id) in ids.into_iter().enumerate() {
            table.insert(
                ActionKey::Index(position as i64 + 1),
                ActionValue::String(id.as_str().to_owned()),
            );
        }

        let mut fields = BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String("host.select".to_owned()),
        );
        fields.insert(ActionKey::Name("ids".to_owned()), ActionValue::Table(table));
        Self { fields }
    }

    /// Routes the action to the host, the plugin or a rejection.
    pub fn route(&self) -> ActionRoute {
        let action_type = self.action_type();

        let Some(name) = action_type.strip_prefix("host.") else {
            return ActionRoute::Plugin;
        };

        match name {
            "open" => match self.fields.get(&ActionKey::Name("id".to_owned())) {
                Some(ActionValue::String(id)) => ActionRoute::Host(HostAction::Open {
                    id: SessionId::new(id.clone()),
                }),
                _ => ActionRoute::Rejected {
                    reason: format!("action `{action_type}` needs a string `id`"),
                },
            },
            "open_uri" => match self.fields.get(&ActionKey::Name("uri".to_owned())) {
                Some(ActionValue::String(uri)) => {
                    ActionRoute::Host(HostAction::OpenUri { uri: uri.clone() })
                }
                _ => ActionRoute::Rejected {
                    reason: format!("action `{action_type}` needs a string `uri`"),
                },
            },
            "open_with" => {
                let Some(ActionValue::String(id)) =
                    self.fields.get(&ActionKey::Name("id".to_owned()))
                else {
                    return ActionRoute::Rejected {
                        reason: format!("action `{action_type}` needs a string `id`"),
                    };
                };
                let Some(ActionValue::String(role)) =
                    self.fields.get(&ActionKey::Name("role".to_owned()))
                else {
                    return ActionRoute::Rejected {
                        reason: format!("action `{action_type}` needs a string `role`"),
                    };
                };
                let Some(role) = Role::parse(role) else {
                    return ActionRoute::Rejected {
                        reason: format!("action `{action_type}` names an unknown role `{role}`"),
                    };
                };
                ActionRoute::Host(HostAction::OpenWith {
                    id: SessionId::new(id.clone()),
                    role,
                })
            }
            "select" => {
                let Some(ActionValue::Table(table)) =
                    self.fields.get(&ActionKey::Name("ids".to_owned()))
                else {
                    return ActionRoute::Rejected {
                        reason: format!("action `{action_type}` needs an `ids` table"),
                    };
                };

                let mut ids = Vec::with_capacity(table.len());
                for value in table.values() {
                    let ActionValue::String(id) = value else {
                        return ActionRoute::Rejected {
                            reason: format!(
                                "action `{action_type}` has a non-string value in `ids`"
                            ),
                        };
                    };
                    ids.push(SessionId::new(id.clone()));
                }

                ActionRoute::Host(HostAction::Select { ids })
            }
            _ => ActionRoute::Rejected {
                reason: format!("unknown host action `{action_type}`"),
            },
        }
    }
}

/// Where an action goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionRoute {
    /// A reserved host action.
    Host(HostAction),
    /// A plugin-defined action.
    Plugin,
    /// A malformed or unknown host action.
    Rejected {
        /// Why the action was rejected.
        reason: String,
    },
}

/// A reserved host action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostAction {
    /// Open one entry.
    Open {
        /// The entry's session id.
        id: SessionId,
    },
    /// Select entries.
    Select {
        /// The session ids, in table order.
        ids: Vec<SessionId>,
    },
    /// Open one URI through the platform's handler (Requirement 37).
    OpenUri {
        /// The URI the plugin built with `action.open_uri`.
        uri: String,
    },
    /// Open one entry with the user's application for a role (Requirement 49).
    OpenWith {
        /// The entry's session id.
        id: SessionId,
        /// The role the user's application fills.
        role: Role,
    },
}

impl HostAction {
    /// The plain action table that routes back to this host action.
    ///
    /// The Shell builds one from a Row_Button_Column press so it travels the
    /// same delivery checks as any pressed action (Requirement 49.11).
    #[must_use]
    pub fn to_action(&self) -> Action {
        let name = |text: &str| ActionKey::Name(text.to_owned());
        let string = |text: &str| ActionValue::String(text.to_owned());
        match self {
            Self::Open { id } => Action::open(id.clone()),
            Self::Select { ids } => Action::select(ids.iter().cloned()),
            Self::OpenUri { uri } => {
                let mut fields = BTreeMap::new();
                fields.insert(name("type"), string("host.open_uri"));
                fields.insert(name("uri"), string(uri));
                Action { fields }
            }
            Self::OpenWith { id, role } => {
                let mut fields = BTreeMap::new();
                fields.insert(name("type"), string("host.open_with"));
                fields.insert(name("id"), string(id.as_str()));
                fields.insert(name("role"), string(role.as_str()));
                Action { fields }
            }
        }
    }
}

/// The application roles an Open_With_Action may name (Requirement 49).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    /// The user's editor.
    Editor,
}

impl Role {
    /// The Role's manifest and action spelling.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Editor => "editor",
        }
    }

    /// Parses the action spelling, case-sensitively.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "editor" => Some(Self::Editor),
            _ => None,
        }
    }
}

/// An action that cannot be constructed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ActionError {
    /// The action has no non-empty string `type`.
    #[error("an action needs a non-empty string `type`")]
    MissingType,
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn fields(action_type: &str) -> BTreeMap<ActionKey, ActionValue> {
        let mut fields = BTreeMap::new();
        fields.insert(
            ActionKey::Name("type".to_owned()),
            ActionValue::String(action_type.to_owned()),
        );
        fields
    }

    #[test]
    fn open_with_rejects_an_unknown_role() {
        let mut fields = fields("host.open_with");
        fields.insert(
            ActionKey::Name("id".to_owned()),
            ActionValue::String("e1".to_owned()),
        );
        fields.insert(
            ActionKey::Name("role".to_owned()),
            ActionValue::String("terminal".to_owned()),
        );
        let action = Action::new(fields).expect("action");
        assert!(matches!(action.route(), ActionRoute::Rejected { .. }));
        assert_eq!(Role::parse("terminal"), None);
        assert_eq!(Role::parse("editor"), Some(Role::Editor));
    }

    #[test]
    fn actions_need_a_non_empty_string_type() {
        assert_eq!(Action::new(BTreeMap::new()), Err(ActionError::MissingType));
        assert_eq!(Action::new(fields("")), Err(ActionError::MissingType));

        let mut wrong_type = BTreeMap::new();
        wrong_type.insert(ActionKey::Name("type".to_owned()), ActionValue::Bool(true));
        assert_eq!(Action::new(wrong_type), Err(ActionError::MissingType));

        assert_eq!(Action::new(fields("notes.toggle")).map(|_| ()), Ok(()));
    }

    #[test]
    fn with_value_changes_only_the_value_field() {
        let action = Action::open(SessionId::new("e1"));
        let changed = action.with_value(ActionValue::Bool(true));

        assert_eq!(
            changed.fields().get(&ActionKey::Name("value".to_owned())),
            Some(&ActionValue::Bool(true))
        );
        assert_eq!(changed.action_type(), "host.open");
        assert_eq!(
            changed.fields().get(&ActionKey::Name("id".to_owned())),
            action.fields().get(&ActionKey::Name("id".to_owned()))
        );
    }

    #[test]
    fn host_actions_route_to_the_host() {
        let open = Action::open(SessionId::new("e1"));
        assert_eq!(
            open.route(),
            ActionRoute::Host(HostAction::Open {
                id: SessionId::new("e1")
            })
        );

        let select = Action::select([SessionId::new("e1"), SessionId::new("e2")]);
        assert_eq!(
            select.route(),
            ActionRoute::Host(HostAction::Select {
                ids: vec![SessionId::new("e1"), SessionId::new("e2")]
            })
        );
    }

    #[test]
    fn plugin_and_rejected_actions_keep_their_reason() {
        assert_eq!(
            Action::new(fields("notes.open")).unwrap().route(),
            ActionRoute::Plugin
        );
        assert!(matches!(
            Action::new(fields("host.missing")).unwrap().route(),
            ActionRoute::Rejected { reason } if reason.contains("host.missing")
        ));
        assert!(matches!(
            Action::new(fields("host.open")).unwrap().route(),
            ActionRoute::Rejected { .. }
        ));
        assert!(matches!(
            Action::new(fields("host.select")).unwrap().route(),
            ActionRoute::Rejected { .. }
        ));
    }

    #[test]
    fn select_keeps_table_order() {
        let ids = [
            SessionId::new("e3"),
            SessionId::new("e1"),
            SessionId::new("e2"),
        ];
        let action = Action::select(ids.clone());

        assert_eq!(
            action.route(),
            ActionRoute::Host(HostAction::Select { ids: ids.to_vec() })
        );
    }

    // Feature: view-frame, Property 8: Action construction and routing
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn construction_accepts_exactly_a_non_empty_string_type(
            action_type in any::<String>(),
            present in any::<bool>(),
        ) {
            let mut map = BTreeMap::new();
            if present {
                map.insert(
                    ActionKey::Name("type".to_owned()),
                    ActionValue::String(action_type.clone()),
                );
            }

            prop_assert_eq!(
                Action::new(map).is_ok(),
                present && !action_type.is_empty()
            );
        }

        #[test]
        fn non_host_types_route_to_the_plugin(action_type in any::<String>()) {
            prop_assume!(!action_type.is_empty());
            prop_assume!(!action_type.starts_with("host."));

            let action = Action::new(fields(&action_type)).expect("valid type");
            prop_assert_eq!(action.route(), ActionRoute::Plugin);
        }

        #[test]
        fn a_host_action_routes_back_to_itself(
            id in any::<String>(),
            uri in any::<String>(),
        ) {
            let id = SessionId::new(id);
            for action in [
                HostAction::Open { id: id.clone() },
                HostAction::Select { ids: vec![id.clone(), SessionId::new("e2")] },
                HostAction::OpenUri { uri: uri.clone() },
                HostAction::OpenWith { id: id.clone(), role: Role::Editor },
            ] {
                prop_assert_eq!(action.to_action().route(), ActionRoute::Host(action));
            }
        }

        #[test]
        fn open_and_select_preserve_the_ids(id in any::<String>()) {
            let id = SessionId::new(id);
            prop_assert_eq!(
                Action::open(id.clone()).route(),
                ActionRoute::Host(HostAction::Open { id: id.clone() })
            );

            let ids = vec![id.clone(), SessionId::new("e2")];
            prop_assert_eq!(
                Action::select(ids.clone()).route(),
                ActionRoute::Host(HostAction::Select { ids })
            );
        }
    }
}
