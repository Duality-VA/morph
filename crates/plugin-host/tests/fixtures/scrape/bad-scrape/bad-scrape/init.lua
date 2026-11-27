-- One valid view and four broken scrape declarations (Requirement 18).
local function want() return true end
local function run() return nil end
return {
    views = {
        {
            id = "fine",
            title = "Fine",
            matches = function(ctx) return 90 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "fine" }) end,
            scrape = { version = 1, fields = { title = "text" }, wants = want, run = run },
        },
        {
            id = "neg-version",
            title = "Neg",
            matches = function(ctx) return 80 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "neg" }) end,
            scrape = { version = -1, fields = { title = "text" }, wants = want, run = run },
        },
        {
            id = "no-fields",
            title = "NoFields",
            matches = function(ctx) return 70 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "nofields" }) end,
            scrape = { version = 1, fields = {}, wants = want, run = run },
        },
        {
            id = "bad-type",
            title = "BadType",
            matches = function(ctx) return 60 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "badtype" }) end,
            scrape = {
                version = 1,
                fields = { title = "text", count = "integer" },
                wants = want,
                run = run,
            },
        },
        {
            id = "no-run",
            title = "NoRun",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "norun" }) end,
            scrape = { version = 1, fields = { title = "text" }, wants = want },
        },
    },
}
