-- A pure front matter parser. It never raises, and returns the fields it could
-- determine, or nil when it found none.
local front_matter = {}

-- The UTF-8 byte order mark, and the field limits of `plugin.md` §9.1.
local BOM = "\239\187\191"
local TEXT_LIMIT = 1024
local TAG_LIMIT = 32

-- Removes leading and trailing whitespace.
local function trim(value)
    local text = string.gsub(value, "^%s+", "")
    return (string.gsub(text, "%s+$", ""))
end

-- Removes surrounding whitespace and one matching pair of surrounding quotes.
local function clean(value)
    local text = trim(value)
    if #text >= 2 then
        local first = string.sub(text, 1, 1)
        local last = string.sub(text, #text)
        if (first == "\"" and last == "\"") or (first == "'" and last == "'") then
            text = string.sub(text, 2, #text - 1)
            text = trim(text)
        end
    end
    return text
end

-- Drops an incomplete or invalid UTF-8 tail, so every value stays valid.
local function valid_utf8(bytes)
    local length, position = utf8.len(bytes)
    while length == nil do
        bytes = string.sub(bytes, 1, position - 1)
        length, position = utf8.len(bytes)
    end
    return bytes
end

-- Splits bytes into lines on LF or CRLF. No CR survives in a line.
local function split_lines(bytes)
    local lines = {}
    local start = 1
    while true do
        local at = string.find(bytes, "\n", start, true)
        if at == nil then
            lines[#lines + 1] = (string.gsub(string.sub(bytes, start), "\r", ""))
            break
        end
        lines[#lines + 1] = (string.gsub(string.sub(bytes, start, at - 1), "\r", ""))
        start = at + 1
    end
    return lines
end

-- True when a line holds no non-whitespace character.
local function is_blank(line)
    return string.match(line, "^%s*$") ~= nil
end

-- Splits the body of an inline tag list on commas and cleans each item.
local function inline_tags(body)
    local tags = {}
    local start = 1
    while true do
        local at = string.find(body, ",", start, true)
        if at == nil then
            tags[#tags + 1] = clean(string.sub(body, start))
            break
        end
        tags[#tags + 1] = clean(string.sub(body, start, at - 1))
        start = at + 1
    end
    return tags
end

-- The text of a block-list item, or nil when the line is not one.
local function block_item(line)
    return string.match(line, "^%s*%-%s*(.*)$")
end

-- Reads `title` and `tags` from the front matter lines.
local function parse_front(front)
    local title = nil
    local tags = {}
    local key = nil
    for _, line in ipairs(front) do
        if not is_blank(line) and string.match(line, "^%s*#") == nil then
            local name, rest = string.match(line, "^([%w_%-%.]+)%s*:%s*(.*)$")
            if name ~= nil and string.match(line, "^%s") == nil then
                key = name
                if name == "title" then
                    local value = clean(rest)
                    if value ~= "" then
                        title = value
                    end
                elseif name == "tags" then
                    local body = trim(rest)
                    local first = string.sub(body, 1, 1)
                    local last = string.sub(body, -1)
                    if first == "[" and last == "]" then
                        local items = inline_tags(string.sub(body, 2, -2))
                        for _, item in ipairs(items) do
                            tags[#tags + 1] = item
                        end
                    elseif body ~= "" then
                        tags[#tags + 1] = clean(body)
                    end
                end
            elseif key == "tags" then
                local item = block_item(line)
                if item ~= nil then
                    tags[#tags + 1] = clean(item)
                end
            end
        end
    end
    return title, tags
end

-- Drops empty and oversize tags and keeps the first 32, in order.
local function keep_tags(tags)
    local kept = {}
    for _, tag in ipairs(tags) do
        if tag ~= "" and #tag <= TEXT_LIMIT then
            kept[#kept + 1] = tag
            if #kept == TAG_LIMIT then
                break
            end
        end
    end
    return kept
end

-- Removes a Markdown ATX heading marker (up to 3 spaces, 1-6 `#`, then
-- whitespace or end of line), leaving any other `#` run alone.
local function strip_heading(line)
    local indent, hashes, rest = string.match(line, "^( *)(#+)(.*)$")
    if hashes == nil or #indent > 3 or #hashes > 6 then
        return line
    end
    if rest ~= "" and string.match(rest, "^%s") == nil then
        return line
    end
    return (string.gsub(rest, "^%s+", ""))
end

-- The first paragraph starting at `first`, with heading markers removed.
local function first_paragraph(lines, first)
    local paragraph = {}
    local index = first
    while index <= #lines and is_blank(lines[index]) do
        index = index + 1
    end
    while index <= #lines and not is_blank(lines[index]) do
        paragraph[#paragraph + 1] = strip_heading(lines[index])
        index = index + 1
    end
    local text = ""
    for position, line in ipairs(paragraph) do
        if position > 1 then
            text = text .. "\n"
        end
        text = text .. line
    end
    return text
end

-- Cuts text to `limit` bytes on a UTF-8 character boundary.
local function cut(text, limit)
    if #text <= limit then
        return text
    end
    local prefix = string.sub(text, 1, limit)
    local length, position = utf8.len(prefix)
    while length == nil do
        prefix = string.sub(prefix, 1, position - 1)
        length, position = utf8.len(prefix)
    end
    return prefix
end

-- Parses `bytes` into `title`, `tags`, and `excerpt`, or nil when none.
function front_matter.parse(bytes)
    if type(bytes) ~= "string" then
        return nil
    end
    if string.sub(bytes, 1, 3) == BOM then
        bytes = string.sub(bytes, 4)
    end
    bytes = valid_utf8(bytes)
    local lines = split_lines(bytes)

    local front = nil
    local body = 1
    if lines[1] == "---" then
        local closing = nil
        for index = 2, #lines do
            if lines[index] == "---" then
                closing = index
                break
            end
        end
        if closing ~= nil then
            front = {}
            for index = 2, closing - 1 do
                front[#front + 1] = lines[index]
            end
            body = closing + 1
        else
            body = 2
        end
    end

    local title = nil
    local tags = {}
    if front ~= nil then
        title, tags = parse_front(front)
    end
    if title ~= nil then
        title = cut(title, TEXT_LIMIT)
    end
    tags = keep_tags(tags)
    local excerpt = cut(first_paragraph(lines, body), TEXT_LIMIT)

    local result = {}
    local found = false
    if title ~= nil and title ~= "" then
        result.title = title
        found = true
    end
    if #tags > 0 then
        result.tags = tags
        found = true
    end
    if excerpt ~= "" then
        result.excerpt = excerpt
        found = true
    end
    if not found then
        return nil
    end
    return result
end

return front_matter
