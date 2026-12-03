-- Reads one bill workbook into fields. Every bill in the folder uses the same
-- layout: the vendor in the first cell, labelled header values (Invoice No,
-- Invoice Date, Due Date, Category), line items, then labelled totals
-- (Subtotal, GST, Total, Amount Paid, Balance Due, Status).
local bill = {}

-- The amount bands, lowest first. `upto` is exclusive; the last band is open.
bill.BANDS = {
    { id = "under-50k", title = "Under ₹50k", upto = 50000 },
    { id = "50k-1l", title = "₹50k – ₹1L", upto = 100000 },
    { id = "1l-1-5l", title = "₹1L – ₹1.5L", upto = 150000 },
    { id = "1-5l-2l", title = "₹1.5L – ₹2L", upto = 200000 },
    { id = "over-2l", title = "₹2L and above" },
}

-- The fields every bill view scrapes.
bill.FIELDS = {
    vendor = "text", invoice = "text", category = "text", status = "text",
    date = "time", due = "time",
    total = "number", paid = "number", balance = "number", band = "number",
}

-- Labels and the field each one fills; matched case-insensitively.
local LABELS = {
    ["invoice no"] = "invoice", ["invoice date"] = "date", ["due date"] = "due",
    category = "category", total = "total", ["amount paid"] = "paid",
    ["balance due"] = "balance", status = "status",
}

-- "ACME INDUSTRIAL SUPPLIES" as "Acme Industrial Supplies".
local function title_case(text)
    return (string.gsub(string.lower(text), "(%a)([%w']*)", function(first, rest)
        return string.upper(first) .. rest
    end))
end

-- A cell as a number, accepting grouped text such as "1,11,176".
local function number_of(value)
    if type(value) == "number" then return value end
    if type(value) == "string" then return tonumber((string.gsub(value, "[,%s₹]", ""))) end
    return nil
end

-- The index of the amount band `amount` falls in.
function bill.band_of(amount)
    for index, band in ipairs(bill.BANDS) do
        if band.upto == nil or amount < band.upto then return index end
    end
    return #bill.BANDS
end

-- Whether a bill is overdue at `now`: money is still owed after the due date.
function bill.overdue(fields, now)
    return fields.due ~= nil and fields.due < now and (fields.balance or 0) > 0
end

-- The display status at `now`: Paid, Overdue, Partly paid or Unpaid.
function bill.state(fields, now)
    if fields.status == "Paid" then return "Paid" end
    if bill.overdue(fields, now) then return "Overdue" end
    return fields.status or "Needs review"
end

-- The scraper's `wants`: spreadsheet files only.
function bill.wants(entry)
    return entry.kind == "file" and (entry.ext == "xlsx" or entry.ext == "xls" or entry.ext == "ods")
end

-- The scraper's `run`: the fields of one bill, or nil when it is not a bill.
function bill.read(entry)
    local sheet = doc.read(entry.id, { max_rows = 80 })
    if sheet == nil or sheet.tables == nil or sheet.tables[1] == nil then return nil end
    local out = {}
    local columns = sheet.tables[1].columns or 8
    for _, row in ipairs(sheet.tables[1].rows) do
        for c = 1, columns do
            local cell = row[c]
            if type(cell) == "string" then
                if out.vendor == nil and string.find(cell, "%a") then
                    out.vendor = title_case(cell)
                end
                local key = LABELS[string.lower((string.gsub(cell, "^%s*(.-)%s*$", "%1")))]
                if key ~= nil then
                    -- The value is the next non-empty cell to the right.
                    local value
                    for k = c + 1, columns do
                        if row[k] ~= nil and row[k] ~= "" then value = row[k] break end
                    end
                    if key == "date" or key == "due" then
                        out[key] = type(value) == "string" and doc.parse_date(value) or nil
                    elseif key == "total" or key == "paid" or key == "balance" then
                        out[key] = number_of(value)
                    elseif value ~= nil then
                        out[key] = tostring(value)
                    end
                end
            end
        end
    end
    if out.total == nil then return out.vendor and { vendor = out.vendor, status = "Needs review" } or nil end
    out.paid = out.paid or 0
    out.balance = out.balance or math.max(out.total - out.paid, 0)
    out.band = bill.band_of(out.total)
    return out
end

-- Both views keep colour for one thing, a bill that is overdue: money is owed
-- and the due date has passed. Every other status is plain text.
bill.OVERDUE_RULE = {
    all = {
        { field = "fields.due", before_now = true },
        { field = "fields.balance", gt = 0 },
    },
    tone = "danger",
}

-- The status rules: plain text, with Overdue in red. A paid, part-paid or unpaid
-- bill shows the workbook's own word in the normal tone.
bill.STATUS_RULES = {
    {
        all = {
            { field = "fields.due", before_now = true },
            { field = "fields.balance", gt = 0 },
        },
        tone = "danger", text = "Overdue",
    },
}

-- A balance of nothing reads "Settled" in muted text; any other balance is plain.
bill.BALANCE_RULES = {
    { lte = 0, tone = "muted", text = "Settled" },
}

-- Adds up the scraped bills: count, total, outstanding and overdue.
function bill.totals(entries, now)
    local t = { count = 0, total = 0, outstanding = 0, overdue = 0 }
    for _, e in ipairs(entries) do
        local f = e.fields or {}
        if f.total then
            t.count = t.count + 1
            t.total = t.total + f.total
            t.outstanding = t.outstanding + (f.balance or 0)
            if bill.overdue(f, now) then t.overdue = t.overdue + 1 end
        end
    end
    return t
end

return bill
