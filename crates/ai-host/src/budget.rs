//! The per-Turn resource budget.
//!
//! A Turn may dispatch at most 150 tool calls, use at most 200,000 tokens and
//! send at most 512 KiB of file content. Tokens are the largest prompt any one
//! model call sent plus every output token: a tool loop re-sends the whole
//! conversation on each call, so summing the prompts would count the same text
//! once per call and stop a long turn far below the model's real context. Every counter uses checked or
//! saturating arithmetic, so an overflow cannot wrap a limit back to zero.
//! A reservation that would exceed a limit is refused and does not change the
//! counters.

/// The most tool calls one Turn may dispatch.
pub const MAX_TOOL_CALLS: u16 = 150;
/// The most tokens one Turn may use.
pub const MAX_TOKENS: u64 = 200_000;
/// The most file-content bytes one Turn may send.
pub const MAX_CONTENT_BYTES: u64 = 512 * 1024;

/// The counter that reached its limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BudgetLimit {
    /// [`MAX_TOOL_CALLS`].
    ToolCalls,
    /// [`MAX_TOKENS`].
    Tokens,
    /// [`MAX_CONTENT_BYTES`].
    ContentBytes,
}

impl BudgetLimit {
    /// A short sentence the transcript can show.
    pub const fn message(self) -> &'static str {
        match self {
            Self::ToolCalls => view_model::assistant::TOOL_CALL_LIMIT_NOTICE,
            Self::Tokens => "This turn reached its token limit.",
            Self::ContentBytes => "This turn reached its content limit.",
        }
    }
}

/// A refused reservation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the turn budget is exhausted: {limit:?}")]
pub struct BudgetExceeded {
    /// The limit that was reached.
    pub limit: BudgetLimit,
}

/// The counters for one Turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TurnBudget {
    tool_calls: u16,
    /// The largest prompt one model call of this Turn sent.
    peak_input: u64,
    /// The output tokens of every call, plus anything charged by
    /// [`TurnBudget::charge_tokens`].
    tokens: u64,
    content_bytes: u64,
}

impl TurnBudget {
    /// A fresh budget for a new Turn.
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserves one tool call before dispatch.
    pub fn reserve_call(&mut self) -> Result<(), BudgetExceeded> {
        let next = self.tool_calls.checked_add(1).ok_or(BudgetExceeded {
            limit: BudgetLimit::ToolCalls,
        })?;
        if next > MAX_TOOL_CALLS {
            return Err(BudgetExceeded {
                limit: BudgetLimit::ToolCalls,
            });
        }
        self.tool_calls = next;
        Ok(())
    }

    /// Charges provider-reported input plus output tokens.
    pub fn charge_tokens(&mut self, tokens: u64) -> Result<(), BudgetExceeded> {
        let next = self.tokens.saturating_add(tokens);
        if next.saturating_add(self.peak_input) > MAX_TOKENS {
            return Err(BudgetExceeded {
                limit: BudgetLimit::Tokens,
            });
        }
        self.tokens = next;
        Ok(())
    }

    /// Charges one model call's reported usage.
    ///
    /// The prompt counts once, as the largest seen so far, because every call
    /// of a tool loop re-sends the earlier ones; the output counts in full.
    pub fn charge_usage(&mut self, input: u64, output: u64) -> Result<(), BudgetExceeded> {
        let peak = self.peak_input.max(input);
        let total = peak.saturating_add(self.tokens).saturating_add(output);
        if total > MAX_TOKENS {
            return Err(BudgetExceeded {
                limit: BudgetLimit::Tokens,
            });
        }
        self.peak_input = peak;
        self.tokens = self.tokens.saturating_add(output);
        Ok(())
    }

    /// Charges file-content bytes before a result is sent.
    pub fn charge_content(&mut self, bytes: u64) -> Result<(), BudgetExceeded> {
        let next = self.content_bytes.saturating_add(bytes);
        if next > MAX_CONTENT_BYTES {
            return Err(BudgetExceeded {
                limit: BudgetLimit::ContentBytes,
            });
        }
        self.content_bytes = next;
        Ok(())
    }

    /// The fallback token charge for `characters` when usage is unknown.
    ///
    /// Ceiling division by four, without overflow even at `usize::MAX`.
    pub const fn estimate_tokens(characters: usize) -> u64 {
        let characters = characters as u64;
        characters.div_ceil(4)
    }

    /// Charges the fallback estimate for `characters`.
    pub fn charge_unknown_tokens(&mut self, characters: usize) -> Result<u64, BudgetExceeded> {
        let estimate = Self::estimate_tokens(characters);
        self.charge_tokens(estimate)?;
        Ok(estimate)
    }

    /// Replaces an earlier estimate with the provider's reported usage.
    ///
    /// The reported value is charged instead of the estimate, so a response is
    /// never counted twice.
    pub fn replace_estimate(&mut self, estimate: u64, reported: u64) -> Result<(), BudgetExceeded> {
        let uncounted = self.tokens.saturating_sub(estimate);
        let next = uncounted.saturating_add(reported);
        if next.saturating_add(self.peak_input) > MAX_TOKENS {
            return Err(BudgetExceeded {
                limit: BudgetLimit::Tokens,
            });
        }
        self.tokens = next;
        Ok(())
    }

    /// Tool calls used.
    pub fn tool_calls_used(&self) -> u16 {
        self.tool_calls
    }

    /// Tokens used: the largest prompt plus every output.
    pub fn tokens_used(&self) -> u64 {
        self.tokens.saturating_add(self.peak_input)
    }

    /// File-content bytes used.
    pub fn content_used(&self) -> u64 {
        self.content_bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn each_limit_refuses_the_next_unit() {
        let mut budget = TurnBudget::new();
        for _ in 0..MAX_TOOL_CALLS {
            budget.reserve_call().expect("within the call limit");
        }
        assert_eq!(
            budget.reserve_call(),
            Err(BudgetExceeded {
                limit: BudgetLimit::ToolCalls
            })
        );

        let mut budget = TurnBudget::new();
        budget
            .charge_tokens(MAX_TOKENS)
            .expect("exactly at the limit");
        assert_eq!(
            budget.charge_tokens(1),
            Err(BudgetExceeded {
                limit: BudgetLimit::Tokens
            })
        );

        let mut budget = TurnBudget::new();
        budget
            .charge_content(MAX_CONTENT_BYTES)
            .expect("exactly at the limit");
        assert_eq!(
            budget.charge_content(1),
            Err(BudgetExceeded {
                limit: BudgetLimit::ContentBytes
            })
        );
    }

    #[test]
    fn a_long_tool_loop_pays_for_its_prompt_once() {
        // 40 calls that each re-send a growing prompt of up to 40K tokens: the
        // sum is 820K, but the context never exceeded 40K.
        let mut budget = TurnBudget::new();
        for call in 1..=40u64 {
            budget
                .charge_usage(call * 1_000, 150)
                .expect("a growing prompt is one context, not forty");
        }
        assert_eq!(budget.tokens_used(), 40_000 + 40 * 150);

        // A real overflow is still refused, and refusing changes nothing.
        let before = budget;
        assert_eq!(
            budget.charge_usage(MAX_TOKENS, 1),
            Err(BudgetExceeded {
                limit: BudgetLimit::Tokens
            })
        );
        assert_eq!(budget, before);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        #[test]
        fn usage_never_exceeds_the_token_limit(
            calls in proptest::collection::vec((0u64..=120_000, 0u64..=20_000), 0..30),
        ) {
            let mut budget = TurnBudget::new();
            for (input, output) in calls {
                let _ = budget.charge_usage(input, output);
                prop_assert!(budget.tokens_used() <= MAX_TOKENS);
            }
        }

        // Feature: ai-panel, Property 28: Turn budgets never dispatch beyond a limit
        // **Validates: Requirements 22.1, 22.2**
        #[test]
        fn budgets_never_dispatch_beyond_a_limit(
            calls in 0u16..=40,
            tokens in 0u64..=250_000,
            bytes in 0u64..=600_000,
        ) {
            let mut budget = TurnBudget::new();
            let mut accepted_calls = 0u16;
            for _ in 0..calls {
                if budget.reserve_call().is_ok() {
                    accepted_calls += 1;
                }
                prop_assert!(budget.tool_calls_used() <= MAX_TOOL_CALLS);
            }
            prop_assert_eq!(accepted_calls, calls.min(MAX_TOOL_CALLS));

            let mut budget = TurnBudget::new();
            let ok = budget.charge_tokens(tokens).is_ok();
            prop_assert_eq!(ok, tokens <= MAX_TOKENS);
            prop_assert!(budget.tokens_used() <= MAX_TOKENS);

            let mut budget = TurnBudget::new();
            let ok = budget.charge_content(bytes).is_ok();
            prop_assert_eq!(ok, bytes <= MAX_CONTENT_BYTES);
            prop_assert!(budget.content_used() <= MAX_CONTENT_BYTES);
        }

        // Feature: ai-panel, Property 29: Unknown token usage uses ceiling division
        // **Validates: Requirements 22.3**
        #[test]
        fn unknown_usage_uses_ceiling_division(characters in 0usize..=600_000) {
            let estimate = TurnBudget::estimate_tokens(characters);
            prop_assert_eq!(estimate, (characters as u64).div_ceil(4));
            let mut budget = TurnBudget::new();
            let charged = budget.charge_unknown_tokens(characters).expect("within budget");
            prop_assert_eq!(charged, estimate);

            let reported = estimate.saturating_add(7);
            budget
                .replace_estimate(estimate, reported)
                .expect("the replacement is within budget");
            prop_assert_eq!(budget.tokens_used(), reported);
        }
    }
}
