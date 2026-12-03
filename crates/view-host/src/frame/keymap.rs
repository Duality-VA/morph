//! Keyboard chords and their modifiers.

pub use crate::frame::message::FrameCommand;

/// A key and its four modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord {
    /// The logical key.
    pub key: KeyName,
    /// The exact modifier state.
    pub mods: Mods,
}

/// A logical key known to the frame keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyName {
    /// Left arrow.
    ArrowLeft,
    /// Right arrow.
    ArrowRight,
    /// Up arrow.
    ArrowUp,
    /// Down arrow.
    ArrowDown,
    /// Home.
    Home,
    /// End.
    End,
    /// Page up.
    PageUp,
    /// Page down.
    PageDown,
    /// Backspace.
    Backspace,
    /// Delete.
    Delete,
    /// Escape.
    Escape,
    /// Tab.
    Tab,
    /// Enter.
    Enter,
    /// F2.
    F2,
    /// F5.
    F5,
    /// A lowercase ASCII character.
    Char(char),
}

/// The four modifier keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    /// Control.
    pub ctrl: bool,
    /// Alt.
    pub alt: bool,
    /// Shift.
    pub shift: bool,
    /// The Super/Windows key.
    pub logo: bool,
}

/// Whether a command fires or yields to a focused text field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InTextField {
    /// The command fires even while a text field has focus.
    Fires,
    /// The text field wins; the command does not fire.
    TextWins,
}

/// One row of the frame keymap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyBinding {
    /// The exact chord.
    pub chord: KeyChord,
    /// The command to run.
    pub command: FrameCommand,
    /// What happens inside a text field.
    pub in_text_field: InTextField,
    /// Whether auto-repeat fires the command.
    pub repeats: bool,
    /// The tooltip label.
    pub label: &'static str,
}

const NO_MODS: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
    logo: false,
};
const CTRL: Mods = Mods {
    ctrl: true,
    ..NO_MODS
};
const ALT: Mods = Mods {
    alt: true,
    ..NO_MODS
};
const SHIFT: Mods = Mods {
    shift: true,
    ..NO_MODS
};
const CTRL_SHIFT: Mods = Mods {
    ctrl: true,
    shift: true,
    ..NO_MODS
};

/// The assistant panel's toggle chord (Requirement 5.1).
///
/// It is deliberately not a [`KEYMAP`] row: the assistant interceptor consumes
/// it before the frame reducer, so it fires inside a text field and never
/// repeats.
pub const ASSISTANT_TOGGLE: KeyChord = KeyChord {
    key: KeyName::Char('a'),
    mods: CTRL_SHIFT,
};

/// The assistant toggle's tooltip label.
pub const ASSISTANT_TOGGLE_LABEL: &str = "Ctrl+Shift+A";

/// The view switcher's chord label.
pub const VIEW_SWITCHER_LABEL: &str = "Ctrl+Shift+V";

/// Whether `chord` is the assistant panel's toggle.
pub fn is_assistant_toggle(chord: KeyChord) -> bool {
    chord.key == ASSISTANT_TOGGLE.key
        && chord.mods.ctrl == ASSISTANT_TOGGLE.mods.ctrl
        && chord.mods.alt == ASSISTANT_TOGGLE.mods.alt
        && chord.mods.shift == ASSISTANT_TOGGLE.mods.shift
        && chord.mods.logo == ASSISTANT_TOGGLE.mods.logo
}

/// The whole map, one row per binding, in `view.md` §4.7 order.
pub static KEYMAP: [KeyBinding; 24] = [
    KeyBinding {
        chord: KeyChord {
            key: KeyName::ArrowLeft,
            mods: ALT,
        },
        command: FrameCommand::Back,
        in_text_field: InTextField::Fires,
        repeats: true,
        label: "Alt+Left",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::ArrowRight,
            mods: ALT,
        },
        command: FrameCommand::Forward,
        in_text_field: InTextField::Fires,
        repeats: true,
        label: "Alt+Right",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::ArrowUp,
            mods: ALT,
        },
        command: FrameCommand::Up,
        in_text_field: InTextField::Fires,
        repeats: true,
        label: "Alt+Up",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Backspace,
            mods: NO_MODS,
        },
        command: FrameCommand::Up,
        in_text_field: InTextField::TextWins,
        repeats: true,
        label: "Backspace",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::F5,
            mods: NO_MODS,
        },
        command: FrameCommand::Refresh,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "F5",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('l'),
            mods: CTRL,
        },
        command: FrameCommand::EditPath,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+L",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('f'),
            mods: CTRL,
        },
        command: FrameCommand::FocusFilter,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+F",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('h'),
            mods: CTRL,
        },
        command: FrameCommand::ToggleHidden,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+H",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('a'),
            mods: CTRL,
        },
        command: FrameCommand::SelectAll,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Ctrl+A",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('c'),
            mods: CTRL,
        },
        command: FrameCommand::Copy,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Ctrl+C",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('x'),
            mods: CTRL,
        },
        command: FrameCommand::Cut,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Ctrl+X",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('v'),
            mods: CTRL,
        },
        command: FrameCommand::Paste,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Ctrl+V",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::F2,
            mods: NO_MODS,
        },
        command: FrameCommand::Rename,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "F2",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Delete,
            mods: NO_MODS,
        },
        command: FrameCommand::Trash,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Delete",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Delete,
            mods: SHIFT,
        },
        command: FrameCommand::DeletePermanently,
        in_text_field: InTextField::TextWins,
        repeats: false,
        label: "Shift+Delete",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('n'),
            mods: CTRL_SHIFT,
        },
        command: FrameCommand::NewFolder,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+Shift+N",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Escape,
            mods: NO_MODS,
        },
        command: FrameCommand::Escape,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Esc",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Tab,
            mods: NO_MODS,
        },
        command: FrameCommand::FocusNext,
        in_text_field: InTextField::Fires,
        repeats: true,
        label: "Tab",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Tab,
            mods: SHIFT,
        },
        command: FrameCommand::FocusPrevious,
        in_text_field: InTextField::Fires,
        repeats: true,
        label: "Shift+Tab",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('t'),
            mods: CTRL,
        },
        command: FrameCommand::NewTab,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+T",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('w'),
            mods: CTRL,
        },
        command: FrameCommand::CloseTab,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+W",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Tab,
            mods: CTRL,
        },
        command: FrameCommand::NextTab,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+Tab",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Tab,
            mods: CTRL_SHIFT,
        },
        command: FrameCommand::PreviousTab,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: "Ctrl+Shift+Tab",
    },
    KeyBinding {
        chord: KeyChord {
            key: KeyName::Char('v'),
            mods: CTRL_SHIFT,
        },
        command: FrameCommand::ViewSwitcher,
        in_text_field: InTextField::Fires,
        repeats: false,
        label: VIEW_SWITCHER_LABEL,
    },
];

/// Looks up a chord with an exact key and modifier match.
pub fn lookup(chord: KeyChord) -> Option<&'static KeyBinding> {
    KEYMAP.iter().find(|binding| binding.chord == chord)
}

/// Resolves a chord, repeat state and text-field focus to a command.
pub fn resolve(chord: KeyChord, repeat: bool, text_field_focused: bool) -> Option<FrameCommand> {
    let binding = lookup(chord)?;

    if repeat && !binding.repeats {
        return None;
    }
    if text_field_focused && binding.in_text_field == InTextField::TextWins {
        return None;
    }

    Some(binding.command)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn keymap_has_the_twenty_four_documented_rows() {
        assert_eq!(KEYMAP.len(), 24);
        assert_eq!(
            KEYMAP
                .iter()
                .map(|binding| binding.label)
                .collect::<Vec<_>>(),
            vec![
                "Alt+Left",
                "Alt+Right",
                "Alt+Up",
                "Backspace",
                "F5",
                "Ctrl+L",
                "Ctrl+F",
                "Ctrl+H",
                "Ctrl+A",
                "Ctrl+C",
                "Ctrl+X",
                "Ctrl+V",
                "F2",
                "Delete",
                "Shift+Delete",
                "Ctrl+Shift+N",
                "Esc",
                "Tab",
                "Shift+Tab",
                "Ctrl+T",
                "Ctrl+W",
                "Ctrl+Tab",
                "Ctrl+Shift+Tab",
                "Ctrl+Shift+V",
            ]
        );
    }

    #[test]
    fn every_row_resolves_by_its_own_rules() {
        for binding in KEYMAP {
            assert_eq!(
                resolve(binding.chord, false, false),
                Some(binding.command),
                "{}",
                binding.label
            );

            let focused = if binding.in_text_field == InTextField::Fires {
                Some(binding.command)
            } else {
                None
            };
            assert_eq!(
                resolve(binding.chord, false, true),
                focused,
                "{} focused",
                binding.label
            );

            let repeated = binding.repeats.then_some(binding.command);
            assert_eq!(
                resolve(binding.chord, true, false),
                repeated,
                "{} repeat",
                binding.label
            );

            let repeated_and_focused = (binding.repeats
                && binding.in_text_field == InTextField::Fires)
                .then_some(binding.command);
            assert_eq!(
                resolve(binding.chord, true, true),
                repeated_and_focused,
                "{} repeat focused",
                binding.label
            );
        }
    }

    #[test]
    fn the_assistant_chord_fires_inside_text_fields_and_ignores_repeat() {
        assert!(is_assistant_toggle(ASSISTANT_TOGGLE));
        assert_eq!(ASSISTANT_TOGGLE.key, KeyName::Char('a'));
        assert_eq!(ASSISTANT_TOGGLE.mods, CTRL_SHIFT);

        // It is not a frame row, so a text field cannot claim it and the frame
        // reducer never sees it; the assistant interceptor applies the repeat
        // rule itself.
        assert!(
            KEYMAP
                .iter()
                .all(|binding| binding.chord != ASSISTANT_TOGGLE)
        );
        assert_eq!(resolve(ASSISTANT_TOGGLE, false, true), None);
        assert_eq!(resolve(ASSISTANT_TOGGLE, false, false), None);

        assert!(!is_assistant_toggle(KeyChord {
            key: KeyName::Char('a'),
            mods: CTRL,
        }));
        assert!(!is_assistant_toggle(KeyChord {
            key: KeyName::Char('a'),
            mods: Mods {
                logo: true,
                ..CTRL_SHIFT
            },
        }));
    }

    #[test]
    fn lookup_requires_an_exact_modifier_match() {
        assert!(
            lookup(KeyChord {
                key: KeyName::ArrowLeft,
                mods: ALT,
            })
            .is_some()
        );
        assert!(
            lookup(KeyChord {
                key: KeyName::ArrowLeft,
                mods: Mods { shift: true, ..ALT },
            })
            .is_none()
        );
        assert!(
            lookup(KeyChord {
                key: KeyName::Char('c'),
                mods: CTRL_SHIFT,
            })
            .is_none()
        );
        assert!(
            lookup(KeyChord {
                key: KeyName::Char('c'),
                mods: Mods { logo: true, ..CTRL },
            })
            .is_none()
        );
    }

    // Feature: view-frame, Property 17: Keymap text-field precedence
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn resolution_matches_the_table(
            binding in prop::sample::select(KEYMAP.to_vec()),
            repeat in any::<bool>(),
            focused in any::<bool>(),
        ) {
            let expected = if (repeat && !binding.repeats)
                || (focused && binding.in_text_field == InTextField::TextWins)
            {
                None
            } else {
                Some(binding.command)
            };

            prop_assert_eq!(resolve(binding.chord, repeat, focused), expected);
            prop_assert_eq!(
                lookup(binding.chord).map(|candidate| candidate.command),
                Some(binding.command)
            );
        }
    }
}
