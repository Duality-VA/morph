-- Pulls a short summary out of a README: the tagline (a leading blockquote)
-- and the first plain paragraph, with Markdown markup removed.
local readme = {}

-- Removes inline Markdown: emphasis, code ticks, links and images.
local function plain(text)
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

-- Returns { title, tagline, summary, long } from README bytes; any may be nil.
-- `summary` is the first prose paragraph (short), `long` the first few
-- paragraphs together, for a card with room to show more.
function readme.summary(bytes)
    local out = {}
    local paragraphs, current = {}, {}
    local in_code = false
    local function flush()
        if #current > 0 then
            table.insert(paragraphs, plain(table.concat(current, " ")))
            current = {}
        end
    end
    for raw in string.gmatch((bytes or "") .. "\n", "([^\n]*)\n") do
        local line = string.gsub(raw, "\r$", "")
        if string.find(line, "^%s*```") then in_code = not in_code end
        if not in_code then
            local heading = string.match(line, "^#%s+(.+)$")
            local quote = string.match(line, "^>%s?(.*)$")
            if heading and out.title == nil then
                out.title = plain(heading)
            elseif quote and out.tagline == nil and #paragraphs == 0 and #current == 0 then
                if plain(quote) ~= "" then out.tagline = plain(quote) end
            elseif string.find(line, "^%s*$") or structural(line) or quote then
                flush()
            else
                table.insert(current, line)
            end
        end
        if #paragraphs >= 3 then break end
    end
    flush()
    if #paragraphs > 0 then
        out.summary = clip(paragraphs[1], 320)
        out.long = clip(table.concat(paragraphs, "\n\n", 1, math.min(#paragraphs, 3)), 700)
    end
    return out
end

return readme
