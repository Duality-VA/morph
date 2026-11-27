-- Probes for the PR-13 review findings: ui.spacer/divider table copying,
-- namespace locking and action.select key checks.
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column({
                    [1] = ui.spacer({ grow = true }),
                    [2] = ui.divider({}),
                    [3] = ui.text({ value = "x" }),
                })
            end,
        },
    },

    -- Assigning to an existing key of a locked namespace must raise.
    probe_assign_existing = function()
        ui.text = 1
    end,
    probe_assign_new = function()
        ui.image = function() end
    end,
    probe_read_missing = function()
        return ui.missing
    end,
    probe_assign_fmt = function()
        fmt.date = nil
    end,
    probe_assign_log = function()
        log.extra = 1
    end,
    probe_assign_host = function()
        host.platform = "other"
    end,
    probe_assign_fs = function()
        fs.extra = 1
    end,

    -- action.select with a huge, gapped or non-string key must raise.
    probe_select_huge = function()
        return action.select({ [1000000000] = "x" })
    end,
    probe_select_gap = function()
        return action.select({ [1] = "a", [3] = "c" })
    end,
    probe_select_nonstring = function()
        return action.select({ [1] = "a", [2] = 5 })
    end,
    probe_select_ok = function()
        return action.select({ "a", "b" })
    end,
    probe_select_empty = function()
        return action.select({})
    end,
}
