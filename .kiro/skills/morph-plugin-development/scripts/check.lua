-- Offline smoke check for a Morph view plugin, run with a stock Lua 5.4:
--
--   lua5.4 check.lua <plugin-dir> [entry-name ...]
--
-- It reads plugin.toml, loads init.lua with stand-ins for the host API, and
-- for every view calls matches, init and render on a fake folder (names given
-- on the command line, a trailing "/" marks a folder). It then checks the
-- returned definition the way the host's converter does: element types,
-- property names, token values, required properties, element ids, the
-- one-template rule and the node and depth limits. It also calls scrape.wants
-- on every fake entry.
--
-- This is a fast first check, not the host. File contents, scrapers' run,
-- git.status and budgets are not exercised, and fmt.* output is approximate.
-- The final word is always Morph's own diagnostics (the status bar's issues
-- badge). Property lists mirror `fn properties` in
-- crates/plugin-host/src/convert/elements.rs; update them when that changes.

local dir = arg[1]
if not dir then
    io.stderr:write("usage: lua5.4 check.lua <plugin-dir> [entry-name ...]\n")
    os.exit(2)
end
dir = string.gsub(dir, "[/\\]+$", "")

local errors, warnings = 0, 0
local function err(msg) errors = errors + 1; print("ERROR " .. msg) end
local function warn(msg) warnings = warnings + 1; print("WARN  " .. msg) end

local function read_file(path)
    local f = io.open(path, "rb")
    if not f then return nil end
    local text = f:read("a")
    f:close()
    return text
end

local function set(list)
    local s = {}
    for _, v in ipairs(list) do s[v] = true end
    return s
end

---------------------------------------------------------------- manifest
local manifest_text = read_file(dir .. "/plugin.toml")
if not manifest_text then
    err("plugin.toml not found in " .. dir)
    os.exit(1)
end
local manifest = {}
for line in string.gmatch(manifest_text, "[^\r\n]+") do
    local key, value = string.match(line, "^%s*([%w_]+)%s*=%s*\"(.-)\"%s*$")
    if key then manifest[key] = value end
    local pkey, list = string.match(line, "^%s*(permissions)%s*=%s*%[(.-)%]")
    if pkey then manifest.permissions = list end
end
local folder = string.match(dir, "([^/\\]+)$")
for _, key in ipairs({ "id", "name", "version", "api_version", "entry" }) do
    if not manifest[key] or manifest[key] == "" then err("plugin.toml: missing `" .. key .. "`") end
end
if manifest.id then
    if not string.match(manifest.id, "^[a-z0-9-]+$") or #manifest.id > 64 then
        err("plugin.toml: id must be [a-z0-9-], at most 64 characters")
    end
    if manifest.id ~= folder then
        err("plugin.toml: id \"" .. manifest.id .. "\" must equal the folder name \"" .. folder .. "\"")
    end
end
if manifest.api_version and manifest.api_version ~= "1" then err("plugin.toml: api_version must be \"1\"") end
if manifest.version and not string.match(manifest.version, "^%d+%.%d+%.%d+") then
    err("plugin.toml: version must be SemVer, e.g. 0.1.0")
end

---------------------------------------------------------------- tokens
local TONE = set({ "default", "muted", "accent", "danger", "warning", "success" })
local SURFACE = set({ "surface", "raised", "none", "card", "accent", "success", "warning", "danger" })
local TEXT_SIZE = set({ "xs", "sm", "md", "lg", "xl", "xxl" })
local WEIGHT = set({ "regular", "bold" })
local SPACE = set({ "xs", "sm", "md", "lg", "xl" })
local ALIGN = set({ "start", "center", "end" })
local MAX_WIDTH = set({ "sm", "md", "lg", "xl" })
local RADIUS = set({ "none", "sm", "md" })
local BUTTON_STYLE = set({ "primary", "secondary", "ghost" })
local DIRECTION = set({ "vertical", "horizontal" })
local SML = set({ "sm", "md", "lg" })
local SMLXL = set({ "sm", "md", "lg", "xl" })
local SPACE = set({ "xs", "sm", "md", "lg", "xl" })
local ICONS = set({
    "folder", "folder-open", "file", "link", "image", "video", "audio", "archive", "code",
    "document", "spreadsheet", "presentation", "pdf", "note", "text", "drive", "removable",
    "network", "home", "back", "forward", "up", "refresh", "new-folder", "cut", "copy", "paste",
    "rename", "trash", "eye", "eye-off", "settings", "assistant", "views", "rows", "desktop",
    "download", "save", "plugin", "stop", "search", "star", "tag", "calendar", "chevron-down",
    "chevron-right", "chevron-left", "chevron-up", "close", "more", "warning", "check", "plus",
    "history", "new-chat",
})

local PROPS = {
    column = { "gap", "padding", "align", "width", "height", "align_x", "align_y", "max_width", "children" },
    container = { "padding", "tone", "border", "width", "height", "align_x", "align_y", "max_width", "radius", "children" },
    scrollable = { "id", "direction", "width", "height", "children" },
    spacer = { "grow" },
    divider = {},
    text = { "value", "size", "tone", "weight", "wrap", "width", "height" },
    icon = { "name", "tone", "size" },
    badge = { "label", "tone" },
    progress = { "value", "tone" },
    button = { "label", "icon", "style", "on_press", "width", "height" },
    input = { "id", "value", "placeholder", "on_change", "on_submit" },
    toggle = { "id", "label", "value", "on_toggle" },
    select = { "id", "options", "value", "on_select" },
    table = { "columns", "sort", "groups", "group_by", "summary", "folders_first", "icon" },
    tree = { "columns", "sort", "groups", "summary", "folders_first", "icon" },
    grid = { "title", "subtitle", "badges", "tile", "sort", "groups", "group_by", "summary", "folders_first" },
    cards = { "title", "subtitle", "fields", "badge", "image", "tile", "title_align", "surface", "gap", "sort", "group_by", "groups", "summary", "folders_first" },
    image = { "entry", "size", "width", "height" },
}
PROPS.row = PROPS.column
for name, list in pairs(PROPS) do
    local s = set(list)
    s.type = true
    PROPS[name] = s
end
local TEMPLATES = set({ "table", "tree", "grid", "cards" })
local PARENTS = set({ "column", "row", "container", "scrollable" })
local COLUMN_KEYS = set({ "field", "from", "key", "label", "width", "align", "format", "decimals",
    "currency", "rules", "visible", "folders", "default", "button" })
local FORMATS = set({ "text", "size", "count", "date", "day", "relative", "number", "money", "percent" })
local BUILTIN_FIELDS = set({ "name", "size", "modified", "created", "accessed", "mode", "owner",
    "group", "attributes", "kind", "ext", "child_count" })

local function is_asset(name)
    return type(name) == "string" and string.match(name, "^assets/[%w%-_./]+%.svg$") ~= nil
        and not string.find(name, "%.%.")
end

local function field_ref_ok(text)
    if type(text) ~= "string" then return false end
    if BUILTIN_FIELDS[text] then return true end
    local name = string.match(text, "^fields%.([a-z][a-z0-9_]*)$") or string.match(text, "^computed%.([a-z][a-z0-9_]*)$")
    return name ~= nil and #name <= 64
end

---------------------------------------------------------------- definition check
local function check_definition(root, where)
    local nodes, template_seen, ids = 0, false, {}

    local function token(node, path, key, valid, kind, reject)
        local value = node[key]
        if value == nil then return end
        if type(value) ~= "string" or not valid[value] then
            local msg = path .. ": `" .. key .. "` is not a " .. kind .. " token: " .. tostring(value)
            if reject then err(msg .. " (rejects the definition)") else warn(msg .. " (ignored)") end
        end
    end

    local function length(node, path, key)
        local value = node[key]
        if value == nil or value == "fill" or value == "shrink" then return end
        if type(value) == "table" and math.type(value.portion) == "integer" and value.portion >= 1 and value.portion <= 12 then return end
        warn(path .. ": `" .. key .. "` must be \"fill\", \"shrink\" or { portion = 1..12 } (ignored)")
    end

    local function action_ok(node, path, key)
        local value = node[key]
        if value == nil then return end
        if type(value) ~= "table" or type(value.type) ~= "string" or value.type == "" then
            err(path .. ": `" .. key .. "` must be an action table with a string `type`")
        end
    end

    local function element_id(node, path, required)
        local id = node.id
        if id == nil then
            if required then err(path .. ": missing required property `id`") end
            return
        end
        if type(id) ~= "string" or #id == 0 or #id > 64 then
            err(path .. ": `id` must be a string of 1 to 64 bytes")
        elseif ids[id] then
            err(path .. ": duplicate element id \"" .. id .. "\" (first at " .. ids[id] .. ")")
        else
            ids[id] = path
        end
    end

    local function required_string(node, path, key)
        if type(node[key]) ~= "string" then err(path .. ": missing required string property `" .. key .. "`") end
    end

    local function check_template(node, path, kind)
        if kind == "table" or kind == "tree" then
            if node.columns ~= nil then
                if type(node.columns) ~= "table" or #node.columns == 0 then
                    err(path .. ": `columns` must be a non-empty sequence")
                else
                    for i, column in ipairs(node.columns) do
                        local at = path .. ".columns[" .. i .. "]"
                        if type(column) ~= "table" then
                            err(at .. " must be a table")
                        else
                            for key in pairs(column) do
                                if type(key) == "string" and not COLUMN_KEYS[key] then warn(at .. ": unknown key `" .. key .. "`") end
                            end
                            if column.button == nil and column.from == nil and not field_ref_ok(column.field) then
                                err(at .. ": `field` is missing or not a field reference: " .. tostring(column.field))
                            end
                            if column.width ~= nil and (math.type(column.width) ~= "integer" or column.width < 1) then
                                err(at .. ": `width` must be a positive integer")
                            end
                            if column.align ~= nil and not ALIGN[column.align] then err(at .. ": bad `align`") end
                            if column.format ~= nil and not FORMATS[column.format] then warn(at .. ": unknown `format` " .. tostring(column.format)) end
                        end
                    end
                    if node.columns[1] and node.columns[1].field ~= "name" then
                        warn(path .. ": the name column is not first; the host moves or inserts it")
                    end
                end
            end
            if node.icon ~= nil and not (type(node.icon) == "string" and string.match(node.icon, "^fields%.")) then
                warn(path .. ": `icon` must be \"fields.<name>\" (ignored)")
            end
        elseif kind == "grid" then
            for _, key in ipairs({ "title", "subtitle", "badges" }) do
                if node[key] ~= nil and not field_ref_ok(node[key]) then err(path .. ": `" .. key .. "` is not a field reference") end
            end
            token(node, path, "tile", SMLXL, "TileSize", true)
        else
            if node.fields ~= nil and type(node.fields) == "table" and #node.fields > 6 then
                warn(path .. ": cards show at most 6 fields")
            end
            if node.tile ~= nil and not SMLXL[node.tile] then warn(path .. ": `tile` must be sm, md, lg or xl (ignored)") end
            if node.title_align ~= nil and node.title_align ~= "start" and node.title_align ~= "center" and node.title_align ~= "end" then
                warn(path .. ": `title_align` must be start, center or end (ignored)")
            end
            if node.surface ~= nil and node.surface ~= "card" and node.surface ~= "plain" then
                warn(path .. ": `surface` must be card or plain (ignored)")
            end
            token(node, path, "gap", SPACE, "Space", false)
        end
        if node.sort ~= nil then
            if type(node.sort) ~= "table" or not field_ref_ok(node.sort.by) then
                err(path .. ": `sort` needs `by` = a field reference")
            elseif node.sort.dir ~= nil and node.sort.dir ~= "asc" and node.sort.dir ~= "desc" then
                err(path .. ": `sort.dir` must be asc or desc")
            end
        end
        if node.groups ~= nil and node.group_by ~= nil then warn(path .. ": both `groups` and `group_by`; `groups` wins") end
        if type(node.groups) == "table" then
            for i, g in ipairs(node.groups) do
                if type(g) ~= "table" or type(g.id) ~= "string" or type(g.title) ~= "string" or type(g.ids) ~= "table" then
                    err(path .. ".groups[" .. i .. "] needs string `id`, string `title` and an `ids` sequence")
                end
            end
        end
    end

    local function walk(node, path, depth)
        nodes = nodes + 1
        if depth > 32 then err(path .. ": deeper than 32 levels") return end
        if type(node) ~= "table" then err(path .. ": an element must be a table, found " .. type(node)) return end
        local kind = node.type
        if type(kind) ~= "string" or not PROPS[kind] then
            err(path .. ": unknown element type " .. tostring(kind) .. " (rejects the definition)")
            return
        end
        path = path .. "<" .. kind .. ">"
        if TEMPLATES[kind] then
            if template_seen then err(path .. ": a definition may hold at most one template") end
            template_seen = true
            check_template(node, path, kind)
        end
        for key, value in pairs(node) do
            if type(key) == "string" and not PROPS[kind][key] then
                warn(path .. ": unknown property `" .. key .. "` (ignored)")
            elseif math.type(key) == "integer" and not PARENTS[kind] then
                warn(path .. ": positional children are ignored on " .. kind)
            end
            if type(value) == "string" and #value > 4096 then err(path .. ": `" .. tostring(key) .. "` is longer than 4 KiB") end
        end
        if kind == "column" or kind == "row" then
            token(node, path, "gap", SPACE, "Space", true)
            token(node, path, "padding", SPACE, "Space", true)
            token(node, path, "align", ALIGN, "Align", true)
        elseif kind == "container" then
            token(node, path, "padding", SPACE, "Space", true)
            token(node, path, "tone", SURFACE, "SurfaceTone", true)
            token(node, path, "radius", RADIUS, "Radius", false)
        elseif kind == "scrollable" then
            element_id(node, path, false)
            token(node, path, "direction", DIRECTION, "ScrollDirection", true)
        elseif kind == "text" then
            required_string(node, path, "value")
            token(node, path, "size", TEXT_SIZE, "TextSize", true)
            token(node, path, "tone", TONE, "Tone", true)
            token(node, path, "weight", WEIGHT, "Weight", true)
        elseif kind == "icon" then
            required_string(node, path, "name")
            if type(node.name) == "string" and not ICONS[node.name] then
                if not is_asset(node.name) then
                    warn(path .. ": unknown icon \"" .. node.name .. "\" (draws `views`)")
                elseif not read_file(dir .. "/" .. node.name) then
                    warn(path .. ": icon asset " .. node.name .. " not found (draws `views`)")
                end
            end
            token(node, path, "tone", TONE, "Tone", true)
            token(node, path, "size", TEXT_SIZE, "TextSize", true)
        elseif kind == "badge" then
            required_string(node, path, "label")
            token(node, path, "tone", TONE, "Tone", true)
        elseif kind == "progress" then
            if type(node.value) ~= "number" then err(path .. ": missing required number `value`") end
            token(node, path, "tone", TONE, "Tone", true)
        elseif kind == "button" then
            if node.label == nil and node.icon == nil then err(path .. ": a button needs a `label` or an `icon`") end
            token(node, path, "icon", ICONS, "IconName (host icons only on buttons)", true)
            token(node, path, "style", BUTTON_STYLE, "ButtonStyle", true)
            action_ok(node, path, "on_press")
        elseif kind == "input" then
            element_id(node, path, true)
            action_ok(node, path, "on_change")
            action_ok(node, path, "on_submit")
        elseif kind == "toggle" then
            element_id(node, path, true)
            required_string(node, path, "label")
            action_ok(node, path, "on_toggle")
        elseif kind == "select" then
            element_id(node, path, true)
            if type(node.options) ~= "table" then
                err(path .. ": missing required table `options`")
            else
                local found = node.value == nil
                for i, option in ipairs(node.options) do
                    if type(option) ~= "table" or type(option.value) ~= "string" then
                        err(path .. ".options[" .. i .. "] needs a string `value`")
                    elseif option.value == node.value then
                        found = true
                    end
                end
                if not found then warn(path .. ": `value` matches no option (shows nothing chosen)") end
            end
            action_ok(node, path, "on_select")
        elseif kind == "image" then
            token(node, path, "size", SML, "ImageSize", true)
        end
        if PROPS[kind].width then length(node, path, "width") end
        if PROPS[kind].height then length(node, path, "height") end
        if PROPS[kind].max_width then token(node, path, "max_width", MAX_WIDTH, "MaxWidth", false) end
        if PROPS[kind].align_x then token(node, path, "align_x", ALIGN, "Align", false) end
        if PROPS[kind].align_y then token(node, path, "align_y", ALIGN, "Align", false) end

        if PARENTS[kind] then
            local children = {}
            for _, child in ipairs(node) do children[#children + 1] = child end
            if type(node.children) == "table" then
                for _, child in ipairs(node.children) do children[#children + 1] = child end
            end
            if (kind == "container" or kind == "scrollable") and #children ~= 1 then
                err(path .. ": a " .. kind .. " needs exactly one child, found " .. #children)
            end
            for i, child in ipairs(children) do walk(child, path .. "[" .. i .. "]", depth + 1) end
        end
    end

    walk(root, where, 1)
    if nodes > 5000 then err(where .. ": " .. nodes .. " elements; the limit is 5,000") end
    return nodes
end

---------------------------------------------------------------- host stand-ins
local phase = "load"
local function unavailable(name)
    return nil, { code = "NotAvailable", message = name .. " is not available in the " .. phase .. " phase" }
end
local function locked(name, t)
    return setmetatable({}, {
        __index = function(_, key)
            local value = t[key]
            if value == nil then error(name .. "." .. tostring(key) .. " is not defined", 2) end
            return value
        end,
        __newindex = function(_, key) error(name .. "." .. tostring(key) .. " cannot be assigned", 2) end,
    })
end

local ui = {}
for kind in pairs(PROPS) do
    ui[kind] = function(props)
        if phase ~= "render" then return unavailable("ui." .. kind) end
        local copy = {}
        if type(props) == "table" then for k, v in pairs(props) do copy[k] = v end
        elseif kind ~= "spacer" and kind ~= "divider" then error("ui." .. kind .. ": argument 1 must be a table", 2) end
        copy.type = kind
        return copy
    end
end

local action = {
    open = function(id) if phase ~= "render" then return unavailable("action.open") end return { type = "host.open", id = id } end,
    select = function(ids) if phase ~= "render" then return unavailable("action.select") end return { type = "host.select", ids = ids } end,
    open_uri = function(uri) if phase ~= "render" then return unavailable("action.open_uri") end return { type = "host.open_uri", uri = uri } end,
    open_with = function(id, role)
        if phase ~= "render" then return unavailable("action.open_with") end
        if role ~= "editor" then error("action.open_with: role must be \"editor\"", 2) end
        return { type = "host.open_with", id = id, role = role }
    end,
}

local function grouped(n)
    local s = string.format("%d", math.floor(math.abs(n)))
    s = string.reverse((string.gsub(string.reverse(s), "(%d%d%d)", "%1,")))
    return (string.gsub(s, "^,", ""))
end
local fmt = {
    size = function(b) return string.format("%.1f kB", b / 1000) end,
    date = function(ms) return "date(" .. tostring(ms) .. ")" end,
    relative = function(ms, now)
        if math.type(ms) ~= "integer" or math.type(now) ~= "integer" then error("fmt.relative: ms and now must be integers", 2) end
        return "relative"
    end,
    count = function(n, noun)
        if type(noun) ~= "string" then error("fmt.count: argument `noun` must be a string", 2) end
        return grouped(n) .. " " .. noun .. (n == 1 and "" or "s")
    end,
    number = function(v, d) return string.format("%." .. (d or 2) .. "f", v) end,
    money = function(v, c)
        if c ~= nil and not string.match(c, "^%u%u%u$") then error("fmt.money: currency must be three uppercase letters", 2) end
        return string.format("%.2f", v) .. (c and (" " .. c) or "")
    end,
    percent = function(v) return string.format("%.1f%%", v * 100) end,
}
for name, f in pairs(fmt) do
    fmt[name] = function(...)
        if phase == "load" then return unavailable("fmt." .. name) end
        return f(...)
    end
end

local function io_stub(name, phases)
    return function()
        if not phases[phase] then
            -- The host returns NotAvailable quietly; a plugin that ignores it
            -- usually has a bug, so the check reports it.
            warn(name .. " called in " .. phase .. ", where it returns NotAvailable")
            return unavailable(name)
        end
        return nil, { code = "Unsupported", message = name .. " is not simulated by check.lua" }
    end
end
local FS_PHASES = set({ "init", "update", "scrape.run" })
local fs = {}
for _, name in ipairs({ "list", "stat", "read", "count", "find" }) do fs[name] = io_stub("fs." .. name, FS_PHASES) end
local doc = {
    read = io_stub("doc.read", set({ "update", "scrape.run" })),
    parse_date = function(text)
        local y, m, d = string.match(tostring(text), "^(%d%d%d%d)-(%d%d)-(%d%d)")
        if not y then return nil end
        return os.time({ year = tonumber(y), month = tonumber(m), day = tonumber(d), hour = 0 }) * 1000
    end,
}
local git = {
    status = function()
        if not FS_PHASES[phase] then return { is_repo = false, dirty = "?" } end
        return { is_repo = false, dirty = "no" }
    end,
}
local hash = {}
for _, name in ipairs({ "sha1", "sha256", "md5" }) do hash[name] = function() return string.rep("0", 40) end end
local zlib = { inflate = io_stub("zlib.inflate", set({})), inflate_raw = io_stub("zlib.inflate_raw", set({})) }
local log_lines = {}
local log = {}
for _, level in ipairs({ "info", "warn", "error" }) do
    log[level] = function(msg) log_lines[#log_lines + 1] = level .. ": " .. tostring(msg) end
end

local env = {
    assert = assert, error = error, ipairs = ipairs, next = next, pairs = pairs, pcall = pcall,
    select = select, tonumber = tonumber, tostring = tostring, type = type, xpcall = xpcall,
    setmetatable = setmetatable, getmetatable = getmetatable, rawequal = rawequal, rawlen = rawlen,
    string = { byte = string.byte, char = string.char, find = string.find, format = string.format,
        gmatch = string.gmatch, gsub = string.gsub, len = string.len, lower = string.lower,
        match = string.match, pack = string.pack, packsize = string.packsize, rep = string.rep,
        reverse = string.reverse, sub = string.sub, unpack = string.unpack, upper = string.upper },
    table = table, math = math, utf8 = utf8, _VERSION = _VERSION,
    ui = locked("ui", ui), action = locked("action", action), fmt = locked("fmt", fmt),
    fs = locked("fs", fs), doc = locked("doc", doc), git = git, hash = locked("hash", hash),
    zlib = locked("zlib", zlib), log = locked("log", log),
    host = locked("host", { api_version = "1", platform = "linux" }),
    print = function(...) log.info(table.concat({ ... }, "\t")) end,
}
env._G = env
local loaded = {}
env.require = function(name)
    if type(name) ~= "string" or not string.match(name, "^[%w_%-]+[%w_%-%.]*$") or string.find(name, "%.%.") or string.find(name, "%.$") then
        error("require: invalid module name " .. tostring(name), 2)
    end
    if loaded[name] ~= nil then return loaded[name] end
    local path = dir .. "/" .. string.gsub(name, "%.", "/") .. ".lua"
    local source = read_file(path)
    if not source then error("require: module " .. name .. " not found inside the plugin", 2) end
    local chunk, message = load(source, "@" .. path, "t", env)
    if not chunk then error(message, 0) end
    local result = chunk()
    loaded[name] = result == nil and true or result
    return loaded[name]
end

---------------------------------------------------------------- fake folder
local names = {}
for i = 2, #arg do names[#names + 1] = arg[i] end
if #names == 0 then
    names = { "README.md", "Cargo.toml", "notes.md", "photo.png", "report.pdf", "budget.xlsx", "src/", "docs/" }
end
local now = 1796300000000
local entries = {}
for i, raw in ipairs(names) do
    local is_dir = string.sub(raw, -1) == "/"
    local name = is_dir and string.sub(raw, 1, -2) or raw
    local ext = is_dir and "" or string.lower(string.match(name, "^.+%.([^.]+)$") or "")
    entries[i] = {
        id = "e" .. i, name = name, kind = is_dir and "dir" or "file", ext = ext,
        size = (not is_dir) and (1000 * i) or nil, modified = now - i * 3600000,
        created = now - i * 7200000, hidden = false, readonly = false, fields = {},
    }
end
local location = { id = "root", name = folder, display_path = "/home/user/" .. folder }
local ctx = { location = location, sample = entries, platform = "linux" }
local data = {
    entries = entries, children = {}, selection = {}, location = location,
    loading = false, scrape = { done = 0, total = 0 }, now = now,
}

---------------------------------------------------------------- run
local entry_source = read_file(dir .. "/" .. (manifest.entry or "init.lua"))
if not entry_source then err("entry script not found") os.exit(1) end
local chunk, message = load(entry_source, "@" .. dir .. "/" .. (manifest.entry or "init.lua"), "t", env)
if not chunk then err("syntax: " .. message) os.exit(1) end
local ok, plugin = pcall(chunk)
if not ok then err("load: " .. tostring(plugin)) os.exit(1) end
if type(plugin) ~= "table" or type(plugin.views) ~= "table" or #plugin.views == 0 then
    err("init.lua must return { views = { ... } } with at least one view")
    os.exit(1)
end

local seen = {}
for index, view in ipairs(plugin.views) do
    local label = "view " .. index
    if type(view) ~= "table" then err(label .. " is not a table") goto continue end
    if type(view.id) ~= "string" or not string.match(view.id, "^[a-z0-9-]+$") or #view.id > 64 then
        err(label .. ": `id` must be [a-z0-9-], 1 to 64 characters")
    elseif seen[view.id] then
        err(label .. ": duplicate view id " .. view.id)
    end
    seen[view.id or ""] = true
    label = (manifest.id or "?") .. "." .. tostring(view.id)
    if type(view.title) ~= "string" or view.title == "" or #view.title > 128 then err(label .. ": `title` must be 1 to 128 characters") end
    if view.icon ~= nil and not ICONS[view.icon] then
        if not is_asset(view.icon) or not read_file(dir .. "/" .. view.icon) then
            warn(label .. ": icon " .. tostring(view.icon) .. " is not a host icon or an existing assets/*.svg (shows `views`)")
        end
    end
    for _, key in ipairs({ "matches", "init", "render" }) do
        if type(view[key]) ~= "function" then err(label .. ": `" .. key .. "` must be a function") end
    end
    for key in pairs(view) do
        if not set({ "id", "title", "icon", "matches", "init", "render", "update", "scrape" })[key] then
            warn(label .. ": unknown view key `" .. tostring(key) .. "`")
        end
    end
    if type(view.matches) ~= "function" or type(view.init) ~= "function" or type(view.render) ~= "function" then goto continue end

    phase = "matches"
    local ok_m, score = pcall(view.matches, ctx)
    if not ok_m then err(label .. ": matches raised: " .. tostring(score)) score = 0 end
    if score == true then score = 1 elseif score == false or type(score) ~= "number" then score = 0 end
    print("INFO  " .. label .. ": matches scored " .. tostring(score) .. " on the fake folder")

    phase = "init"
    local ok_i, state = pcall(view.init, ctx)
    if not ok_i then err(label .. ": init raised: " .. tostring(state)) goto continue end

    if view.scrape ~= nil then
        local s = view.scrape
        if type(s) ~= "table" or math.type(s.version) ~= "integer" or s.version < 0 or type(s.fields) ~= "table"
            or type(s.wants) ~= "function" or type(s.run) ~= "function" then
            err(label .. ": scrape needs an integer `version`, a `fields` table and `wants`/`run` functions")
        else
            local count = 0
            for name, kind in pairs(s.fields) do
                count = count + 1
                if type(name) ~= "string" or not string.match(name, "^[a-z][a-z0-9_]*$") then err(label .. ": bad field name " .. tostring(name)) end
                if not set({ "text", "number", "bool", "time", "list", "file" })[kind] then err(label .. ": field " .. tostring(name) .. " has unknown type " .. tostring(kind)) end
            end
            if count == 0 or count > 16 then err(label .. ": scrape must declare 1 to 16 fields") end
            phase = "scrape.wants"
            for _, e in ipairs(entries) do
                local ok_w, wanted = pcall(s.wants, e)
                if not ok_w then err(label .. ": wants raised on " .. e.name .. ": " .. tostring(wanted))
                elseif type(wanted) ~= "boolean" then err(label .. ": wants returned " .. type(wanted) .. " for " .. e.name .. "; it must return a boolean") end
            end
        end
    end

    phase = "render"
    local ok_r, definition = pcall(view.render, state, data)
    phase = "idle"
    if not ok_r then
        err(label .. ": render raised: " .. tostring(definition))
    elseif type(definition) ~= "table" or type(definition.type) ~= "string" then
        err(label .. ": render must return an element (did a ui.* call return nil? that means NotAvailable)")
    else
        local count = check_definition(definition, label)
        print("INFO  " .. label .. ": render returned " .. count .. " elements")
    end
    ::continue::
end

for _, line in ipairs(log_lines) do print("LOG   " .. line) end
print(string.format("%d error(s), %d warning(s)", errors, warnings))
os.exit(errors == 0 and 0 or 1)
