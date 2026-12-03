-- Project: a folder tree with Material icons beside a project card that shows
-- the git branch, the last commit, tracked and untracked changes, the README
-- summary and an Open project button. Everything comes from the public API:
-- git.status reads git's own files, fs.read reads the README, and the layout
-- is plain ui.* primitives around one ui.tree template.
local icons = require("views.icons")
local readme = require("views.readme")

-- The most change rows the card draws; the counts stay exact beyond it.
local MAX_ROWS = 120

-- Files whose presence marks a folder as a project.
local MARKERS = {
    ["cargo.toml"] = 3, ["package.json"] = 3, ["pyproject.toml"] = 3, ["go.mod"] = 3,
    ["pom.xml"] = 3, ["build.gradle"] = 3, ["cmakelists.txt"] = 3, ["flake.nix"] = 2,
    makefile = 2, ["readme.md"] = 1, license = 1, ["license.md"] = 1,
}

-- How strongly the open folder looks like a software project.
local function project_score(entries)
    local points = 0
    for _, e in ipairs(entries) do
        if e.kind == "file" then points = points + (MARKERS[string.lower(e.name)] or 0) end
    end
    return points
end

-- Reads git state and the README summary for the open folder.
local function load(location_id, entries)
    local info = { git = git.status(location_id) }
    for _, e in ipairs(entries) do
        if e.kind == "file" and string.lower(e.name) == "readme.md" then
            local bytes = fs.read(e.id, { max_bytes = 16 * 1024 })
            info.readme = readme.summary(bytes)
            break
        end
    end
    return info
end

-- A section label with a count, e.g. "TRACKED 43".
local function section(label, count)
    local row = {
        align = "center", gap = "sm", width = "fill",
        ui.text { value = label, size = "xs", weight = "bold", tone = "muted" },
    }
    if count then
        table.insert(row, ui.text { value = tostring(count), size = "xs", tone = "muted" })
    end
    return ui.row(row)
end

-- One change row on a single line: the file-type icon, the name, its folder
-- in muted text and, for tracked files, a one-letter status. Only a deleted
-- or conflicted file gets a colour; everything else stays quiet.
local function change_row(path, letter, tone)
    local trimmed = string.gsub(path, "/$", "")
    local folder, name = string.match(trimmed, "^(.*)/([^/]+)$")
    name = name or trimmed
    if string.sub(path, -1) == "/" then name = name .. "/" end
    local row = {
        align = "center", gap = "sm", width = "fill",
        ui.icon { name = icons.for_path(path), size = "md" },
        ui.text { value = name, size = "sm" },
    }
    if folder then
        table.insert(row, ui.text { value = folder, size = "xs", tone = "muted" })
    end
    table.insert(row, ui.spacer { grow = true })
    if letter then
        table.insert(row, ui.text { value = letter, size = "xs", weight = "bold", tone = tone or "muted" })
    end
    return ui.container { padding = "xs", width = "fill", ui.row(row) }
end

local LETTERS = {
    modified = { "M", "muted" }, deleted = { "D", "danger" },
    conflict = { "C", "danger" }, type = { "T", "muted" },
}

-- A scrollable list section: a label with a count above its own scroll area.
-- `share` is its portion of the card's height.
local function list_section(label, count, rows, share)
    return ui.column {
        gap = "xs", width = "fill", height = { portion = share },
        section(label, count),
        ui.scrollable {
            id = "project-" .. string.lower(label), direction = "vertical",
            width = "fill", height = "fill",
            ui.column(rows),
        },
    }
end

-- The one-line state: green when clean, amber when there is uncommitted work.
local function state_line(g)
    if not g.is_repo then
        return ui.row {
            align = "center", gap = "sm",
            ui.icon { name = "folder", tone = "muted", size = "md" },
            ui.text { value = "Not a git repository", size = "sm", tone = "muted" },
        }
    end
    if g.clean then
        return ui.row {
            align = "center", gap = "sm",
            ui.icon { name = "check", tone = "success", size = "md" },
            ui.text { value = "Working tree clean", size = "sm", weight = "bold", tone = "success" },
        }
    end
    local parts = {}
    if (g.changed or 0) > 0 then table.insert(parts, (g.changed) .. " changed") end
    if (g.untracked_count or 0) > 0 then table.insert(parts, (g.untracked_count) .. " untracked") end
    if #parts == 0 then parts[1] = "Some files could not be compared" end
    return ui.row {
        align = "center", gap = "sm",
        ui.icon { name = "warning", tone = "warning", size = "md" },
        ui.text { value = table.concat(parts, " · "), size = "sm", weight = "bold", tone = "warning" },
    }
end

-- The tracked and untracked sections; untracked is left out when empty.
local function change_sections(g)
    local out = {}
    local tracked_rows = { gap = "xs", width = "fill" }
    for i, c in ipairs(g.changes or {}) do
        if i > MAX_ROWS then break end
        local mark = LETTERS[c.status] or LETTERS.modified
        table.insert(tracked_rows, change_row(c.path, mark[1], mark[2]))
    end
    local tracked_total = g.changed or #(g.changes or {})
    local untracked = g.untracked or {}
    if tracked_total > 0 then
        if tracked_total > MAX_ROWS then
            table.insert(tracked_rows, ui.text {
                value = "and " .. (tracked_total - MAX_ROWS) .. " more", size = "xs", tone = "muted",
            })
        end
        table.insert(out, list_section("TRACKED", tracked_total, tracked_rows, 3))
    end
    if #untracked > 0 then
        local rows = { gap = "xs", width = "fill" }
        for i, path in ipairs(untracked) do
            if i > MAX_ROWS then break end
            table.insert(rows, change_row(path))
        end
        local total = g.untracked_count or #untracked
        if total > MAX_ROWS then
            table.insert(rows, ui.text {
                value = "and " .. (total - MAX_ROWS) .. " more" .. (g.untracked_partial and " or beyond" or ""),
                size = "xs", tone = "muted",
            })
        end
        table.insert(out, list_section("UNTRACKED", total, rows, 2))
    end
    return out
end

-- The right-hand project card.
local function card(state, data)
    local g = state.info.git or {}
    local about = state.info.readme or {}
    local head = {
        gap = "xs", width = "fill",
        ui.row {
            align = "center", gap = "sm", width = "fill",
            ui.text { value = data.location.name, size = "xxl", weight = "bold" },
            ui.spacer { grow = true },
            ui.button { icon = "refresh", style = "ghost", on_press = { type = "refresh" } },
        },
    }
    if about.tagline then
        table.insert(head, ui.text { value = about.tagline, size = "sm", tone = "muted", wrap = true })
    end
    local parts = { gap = "md", width = "fill", height = "fill", ui.column(head) }

    if g.is_repo then
        -- Branch is the card's one accent; the commit reads as plain text.
        table.insert(parts, ui.row {
            align = "center", gap = "sm",
            ui.container {
                tone = "accent", padding = "xs", radius = "md",
                ui.row {
                    align = "center", gap = "xs",
                    ui.icon { name = "assets/branch.svg", tone = "accent", size = "sm" },
                    ui.text { value = g.branch or "?", size = "sm", weight = "bold", tone = "accent" },
                },
            },
            ui.text {
                value = (g.commit or "—") .. (g.last_time and (" · " .. fmt.relative(g.last_time, data.now)) or ""),
                size = "sm", tone = "muted",
            },
        })
        if g.last_message then
            table.insert(parts, ui.text { value = g.last_message, size = "sm", wrap = true })
        end
    end
    table.insert(parts, state_line(g))

    -- With change lists the card is full, so About stays one short paragraph
    -- under them. Without any (a clean repository, or no git at all) the free
    -- height goes above About, which sits at the bottom with more of the
    -- README, so a short card still reads as finished.
    local sections = g.is_repo and change_sections(g) or {}
    for _, s in ipairs(sections) do
        table.insert(parts, ui.divider())
        table.insert(parts, s)
    end
    local roomy = #sections == 0
    if roomy then table.insert(parts, ui.spacer { grow = true }) end
    local about_text = roomy and (about.long or about.summary) or about.summary
    if about_text then
        table.insert(parts, ui.divider())
        -- The label and its text are one tight block, so the description reads
        -- as belonging to ABOUT and not to the button below.
        table.insert(parts, ui.column {
            gap = "xs", width = "fill",
            section("ABOUT"),
            ui.text { value = about_text, size = "sm", tone = "muted", wrap = true },
        })
        table.insert(parts, ui.spacer {})
    end
    table.insert(parts, ui.button {
        label = "Open project", icon = "folder-open", style = "primary", width = "fill",
        on_press = action.open_with(data.location.id, "editor"),
    })
    return ui.container {
        tone = "card", padding = "lg", width = { portion = 3 }, height = "fill",
        ui.column(parts),
    }
end

local project = {
    id = "project",
    title = "Project",
    icon = "assets/folder-git.svg",

    matches = function(ctx)
        return project_score(ctx.sample) >= 3 and 70 or 0
    end,

    init = function(ctx)
        return { info = load(ctx.location.id, ctx.sample) }
    end,

    update = function(state, act, data)
        if act.type == "refresh" then
            state.info = load(data.location.id, data.entries)
        end
        return state
    end,

    render = function(state, data)
        return ui.row {
            width = "fill", height = "fill", gap = "lg", padding = "sm",
            ui.container {
                width = { portion = 7 }, height = "fill",
                ui.tree {
                    icon = "fields.icon",
                    columns = {
                        { field = "name", label = "Name", width = 5 },
                        { field = "modified", label = "Modified", format = "relative", width = 2 },
                    },
                },
            },
            card(state, data),
        }
    end,

    scrape = {
        version = 2,
        fields = { icon = "text" },
        wants = function(entry) return true end,
        run = function(entry) return { icon = icons.for_entry(entry) } end,
    },
}

return { views = { project } }
