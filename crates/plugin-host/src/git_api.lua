-- The `git` host API: every value comes from git's own files.
--
-- It reads HEAD, refs, packed-refs, logs/HEAD and the index through fs.read
-- and hash.*. No git program runs, the host has no git library, and nothing
-- touches the network. The maybes are deliberate: it never says "no"
-- clean when it is unsure, only "?". See docs/specs/plugin.md §9.
local DIRTY_CAP = 20000                -- a safety bound, not a display limit
local FILES_CAP = 200                  -- changed paths the view can scroll through
local CONFIRM_FILES = 64               -- hash confirmations per project
local CONFIRM_BYTES = 3 * 1024 * 1024  -- bytes read for confirmations per project

-- Returns a name -> entry map of one folder, hidden entries included, or nil.
local function list_names(dir_id)
    local names = {}
    local cursor = nil
    repeat
        local page, err = fs.list(dir_id, { limit = 1000, cursor = cursor, include_hidden = true })
        if page == nil then return nil, err end
        for _, entry in ipairs(page.entries) do names[entry.name] = entry end
        cursor = page.cursor
    until cursor == nil
    return names
end

-- Reads a whole small file, at most `max` bytes; nil when it is larger or unreadable.
local function read_small(entry, max)
    if entry == nil or entry.kind ~= "file" or (entry.size or 0) > max then return nil end
    local bytes, eof = fs.read(entry.id, { max_bytes = math.max(entry.size, 1) })
    if bytes == nil or not eof then return nil end
    return bytes
end

-- Walks a "/"-separated relative path from a folder entry; nil when any step is missing.
local function walk(folder, path)
    local current = folder
    for part in string.gmatch(path, "[^/]+") do
        if current == nil or current.kind ~= "dir" or part == ".." then return nil end
        local names = list_names(current.id)
        current = names and names[part]
    end
    return current
end

-- Finds the git directory of a project folder: the entry, or nil and "none" / "?".
local function git_dir(project)
    local names = list_names(project.id)
    if names == nil then return nil, "?" end
    local dot = names[".git"]
    if dot == nil then return nil, "none" end
    if dot.kind == "dir" then return dot end
    local text = read_small(dot, 1024)
    local target = text and string.match(text, "^gitdir:%s*(.-)%s*$")
    if target == nil then return nil, "?" end
    target = string.gsub(target, "\\", "/")
    if string.find(target, "^/") or string.find(target, "^%a:") then return nil, "?" end
    local found = walk(project, target)
    if found == nil or found.kind ~= "dir" then return nil, "?" end
    return found
end

-- Reads the OFS_DELTA variable-width integer of index v4; returns value and next position.
local function varint(bytes, pos)
    local byte = string.byte(bytes, pos)
    if byte == nil then return nil end
    local value = byte & 0x7f
    pos = pos + 1
    while byte & 0x80 ~= 0 do
        byte = string.byte(bytes, pos)
        if byte == nil or value > (1 << 40) then return nil end
        value = ((value + 1) << 7) | (byte & 0x7f)
        pos = pos + 1
    end
    return value, pos
end

-- Parses .git/index v2, v3 or v4; returns the entries, or nil and the reason for "?".
local function parse_index(bytes, oid_len)
    if bytes == nil or #bytes < 12 then return nil, "unreadable" end
    local signature, version, count, pos = string.unpack(">c4I4I4", bytes)
    if signature ~= "DIRC" or version < 2 or version > 4 then return nil, "unknown index" end
    if count > DIRTY_CAP then return nil, "over the Dirty_Cap" end
    local fixed = ">I4I4I4I4I4I4I4I4I4I4c" .. oid_len .. "I2"
    local entries, previous = {}, ""
    for _ = 1, count do
        local start = pos
        if pos + 62 + oid_len > #bytes then return nil, "truncated" end
        local _, _, mtime_s, mtime_ns, _, _, mode, _, _, size, oid, flags, next_pos =
            string.unpack(fixed, bytes, pos)
        pos = next_pos
        local extra = 0
        if flags & 0x4000 ~= 0 then
            if version < 3 then return nil, "corrupt" end
            extra, pos = string.unpack(">I2", bytes, pos)
        end
        local path
        if version == 4 then
            local drop, suffix
            drop, pos = varint(bytes, pos)
            if drop == nil or drop > #previous then return nil, "corrupt" end
            suffix, pos = string.unpack("z", bytes, pos)
            path = string.sub(previous, 1, #previous - drop) .. suffix
        else
            path, pos = string.unpack("z", bytes, pos)
            -- One NUL was read; 1 to 8 NULs pad the entry to a multiple of 8 bytes.
            pos = start + ((pos - start + 7) // 8) * 8
        end
        previous = path
        entries[#entries + 1] = {
            path = path, kind = mode >> 12, size = size, oid = oid,
            mtime_ms = mtime_s * 1000 + mtime_ns // 1000000,
            stage = (flags >> 12) & 0x3, unchecked_flag = extra & 0x6000 ~= 0,
        }
    end
    while pos + 8 <= #bytes - oid_len do
        local name, length
        name, length, pos = string.unpack(">c4I4", bytes, pos)
        if name == "link" or name == "sdir" then return nil, "split or sparse index" end
        pos = pos + length
    end
    if pos ~= #bytes - oid_len + 1 then return nil, "corrupt" end
    return entries
end

-- Returns the lowercase hex form of a binary object name.
local function hex(oid)
    return (string.gsub(oid, ".", function(c) return string.format("%02x", string.byte(c)) end))
end

-- Compares one index entry with the working tree: "ok", "yes" or "?".
local function check_entry(e, ctx)
    if e.stage ~= 0 then return "yes" end
    if e.unchecked_flag or e.kind ~= 0x8 then return "?" end
    local folder, name = string.match(e.path, "^(.*)/([^/]+)$")
    local names = ctx.folder(folder or "")
    if names == false then return "?" end
    local file = names and names[name or e.path]
    if file == nil or file.kind ~= "file" then return "yes" end
    if (file.size & 0xFFFFFFFF) ~= e.size then return "yes" end
    if file.modified == e.mtime_ms and file.modified < ctx.index_mtime then return "ok" end
    if ctx.files == 0 or file.size > ctx.bytes then return "?" end
    local content = read_small(file, file.size)
    if content == nil then return "?" end
    ctx.files, ctx.bytes = ctx.files - 1, ctx.bytes - #content
    local digest = ctx.hash("blob " .. #content .. "\0" .. content)
    if digest == nil then return "?" end
    if digest == hex(e.oid) then return "ok" end
    -- A mismatch is a change. It could be a line-ending-only change under a
    -- content filter, but the view would rather show the path than hide every
    -- modified file behind "unknown".
    return "yes"
end

-- Computes the Dirty field of one git directory.
local function dirty(project, git, names)
    local config = read_small(names["config"], 64 * 1024) or ""
    local sha256 = string.find(string.lower(config), "objectformat%s*=%s*sha256") ~= nil
    local index = names["index"]
    local bytes = read_small(index, 1024 * 1024)
    local oid_len, digest = sha256 and 32 or 20, sha256 and hash.sha256 or hash.sha1
    -- The index ends with a digest of everything before it; any damage shows here.
    -- With index.skipHash (set by feature.manyFiles) git writes zeros instead.
    if bytes == nil or #bytes < 12 + oid_len then return "?", {}, 0 end
    local trailer = string.sub(bytes, -oid_len)
    if trailer ~= string.rep("\0", oid_len)
        and digest(string.sub(bytes, 1, #bytes - oid_len)) ~= hex(trailer) then
        return "?", {}, 0
    end
    -- string.unpack raises on a malformed entry; pcall turns that into "?".
    local ok, entries = pcall(parse_index, bytes, oid_len)
    if not ok or entries == nil then return "?", {}, 0 end
    local listed = { [""] = list_names(project.id) or false }
    local ctx = {
        index_mtime = index.modified, files = CONFIRM_FILES, bytes = CONFIRM_BYTES,
        hash = sha256 and hash.sha256 or hash.sha1,
    }
    ctx.folder = function(path)
        if listed[path] == nil then
            local parent, name = string.match(path, "^(.*)/([^/]+)$")
            local above = ctx.folder(parent or "")
            local entry = above and above[name or path]
            listed[path] = (entry and entry.kind == "dir" and list_names(entry.id)) or false
        end
        return listed[path]
    end
    local answer = "no"
    local files = {}
    local changed = 0
    for _, e in ipairs(entries) do
        local r = check_entry(e, ctx)
        if r == "yes" then
            answer = "yes"
            changed = changed + 1
            if #files < FILES_CAP then table.insert(files, e.path) end
        elseif r == "?" then
            answer = "?"
        end
    end
    return answer, files, changed
end


-- The host API used by project views. `folder_id` is the open folder's
-- Session_Id. It returns only git's own files; no git program runs.
local function status(folder_id)
    local project = { id = folder_id, kind = "dir" }
    local git, why = git_dir(project)
    if git == nil then
        return { is_repo = false, dirty = why == "?" and "?" or "no" }
    end
    local names = list_names(git.id)
    if names == nil then return { is_repo = true, dirty = "?" } end
    local out = { is_repo = true }
    local head = read_small(names["HEAD"], 1024)
    if head == nil then return { is_repo = true, dirty = "?" } end
    local branch = string.match(head, "^ref: refs/heads/(.-)%s*$")
    local commit = nil
    if branch ~= nil then
        out.branch = branch
        local ref = walk(git, "refs/heads/" .. branch)
        commit = ref and string.match(read_small(ref, 128) or "", "^(%x+)")
        if commit == nil then
            for line in string.gmatch(read_small(names["packed-refs"], 1024 * 1024) or "", "[^\n]+") do
                local hash_text, name = string.match(line, "^(%x+) (%S+)")
                if name == "refs/heads/" .. branch then commit = hash_text end
            end
        end
    else
        commit = string.match(head, "^(%x+)%s*$")
        out.branch = commit and ("detached " .. string.sub(commit, 1, 7)) or "?"
    end
    out.commit = commit and string.sub(commit, 1, 7) or "—"
    local log = walk(git, "logs/HEAD")
    if log ~= nil and log.kind == "file" then
        local offset = math.max((log.size or 0) - 4096, 0)
        local tail = fs.read(log.id, { offset = offset, max_bytes = 4096 })
        local last = nil
        for line in string.gmatch(tail or "", "[^\n]+") do last = line end
        local seconds, message = string.match(last or "", "> (%d+) [%+%-]%d%d%d%d\t(.*)$")
        if seconds ~= nil then
            out.last_time = tonumber(seconds) * 1000
            out.last_message = string.sub(message, 1, 200)
        end
    end
    out.dirty, out.files, out.changed = dirty(project, git, names)
    return out
end

return { status = status }
