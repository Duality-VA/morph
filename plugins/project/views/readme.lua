-- Pulls a short summary out of a README: the tagline (a leading blockquote)
-- and the introduction paragraph, with Markdown and HTML markup removed.
local readme = {}

-- Decodes the few HTML entities that commonly appear in README headers.
local function entities(text)
    text = string.gsub(text, "&nbsp;", " ")
    text = string.gsub(text, "&amp;", "&")
    text = string.gsub(text, "&lt;", "<")
    text = string.gsub(text, "&gt;", ">")
    text = string.gsub(text, "&quot;", "\"")
    text = string.gsub(text, "&#39;", "'")
    return text
end

-- Removes inline Markdown: emphasis, code ticks, links and images.
local function plain(text)
    text = entities(text)
    text = string.gsub(text, "!%[[^%]]*%]%b()", "")
    text = string.gsub(text, "%[([^%]]*)%]%b()", "%1")
    text = string.gsub(text, "%*%*(.-)%*%*", "%1")
    text = string.gsub(text, "__(.-)__", "%1")
    text = string.gsub(text, "`([^`]*)`", "%1")
    text = string.gsub(text, "%s+", " ")
    return (string.gsub(text, "^%s*(.-)%s*$", "%1"))
end

-- Whether a line starts something other than a prose paragraph.
local function structural(line)
    return string.find(line, "^%s*#") or string.find(line, "^%s*[-*+] ")
        or string.find(line, "^%s*%d+%. ") or string.find(line, "^%s*[-*_][-*_][-*_]")
        or string.find(line, "^%s*|") or string.find(line, "^%s*```")
        or string.find(line, "^%s*<") or string.find(line, "^%s*!%[")
end

-- Cuts `text` to at most `max` characters, at a word boundary, with an ellipsis.
local function clip(text, max)
    if utf8.len(text) == nil or utf8.len(text) <= max then return text end
    local cut = string.sub(text, 1, utf8.offset(text, max) - 1)
    cut = string.gsub(cut, "%s+%S*$", "")
    return cut .. "…"
end

-- A paragraph under one of these headings wins over ordinary prose.
local function is_intro(section)
    return string.find(section, "overview", 1, true) ~= nil
        or string.find(section, "introduction", 1, true) ~= nil
end

-- Returns { title, tagline, summary, long } from README bytes; any may be nil.
-- `summary` is the introduction paragraph when the README has an Overview or
-- Introduction section, otherwise the first prose paragraph. `long` holds up
-- to three paragraphs, for a card with room to show more.
function readme.summary(bytes)
    local out = {}
    local intro, other, current = {}, {}, {}
    local in_code, section = false, ""

    local function flush()
        if #current > 0 then
            local text = plain(table.concat(current, " "))
            -- Skip markup-only leftovers such as `&nbsp;·&nbsp;` in a hero.
            if string.find(text, "%w") then
                table.insert(is_intro(section) and intro or other, text)
            end
            current = {}
        end
    end

    for raw in string.gmatch((bytes or "") .. "\n", "([^\n]*)\n") do
        local line = string.gsub(raw, "\r$", "")
        if string.find(line, "^%s*```") then in_code = not in_code end
        if not in_code then
            local marks, heading = string.match(line, "^(#+)%s+(.+)$")
            local quote = string.match(line, "^>%s?(.*)$")
            if marks then
                flush()
                section = plain(heading):lower()
                if out.title == nil or (#marks == 1 and out.from_h1 ~= true) then
                    out.title = plain(heading)
                    out.from_h1 = (#marks == 1)
                end
            elseif quote and out.tagline == nil and #intro == 0 and #other == 0
                and #current == 0 then
                if plain(quote) ~= "" then out.tagline = plain(quote) end
            elseif string.find(line, "^%s*$") or structural(line) or quote then
                flush()
            else
                table.insert(current, line)
            end
        end
    end
    flush()
    out.from_h1 = nil

    local paragraphs = #intro > 0 and intro or other
    if #paragraphs > 0 then
        out.summary = clip(paragraphs[1], 320)
        out.long = clip(table.concat(paragraphs, "\n\n", 1, math.min(#paragraphs, 3)), 700)
    end
    return out
end

return readme
