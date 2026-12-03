-- Bills: the same Excel bills shown two ways. Both views share one scraper
-- (views/bill.lua) that reads each workbook with doc.read; the Cards view
-- groups sheet-preview cards, and the Table view lists every field with sorting.
local bill = require("views.bill")

-- Whether the open folder looks like a folder of bills.
local function bills_score(ctx)
    local sheets, named = 0, 0
    for _, e in ipairs(ctx.sample) do
        if bill.wants(e) then
            sheets = sheets + 1
            if string.find(string.lower(e.name), "bill") or string.find(string.lower(e.name), "invoice") then
                named = named + 1
            end
        end
    end
    local folder = string.lower(ctx.location.name or "")
    if sheets > 0 and (named * 2 >= sheets or string.find(folder, "bill")) then return true end
    return false
end

-- The bottom bar: one muted line of totals, with an optional control at the
-- right. It sits under the list like a status bar, so the list starts at the top.
local function bottom_bar(data, control)
    local t = bill.totals(data.entries, data.now)
    local line
    if data.scrape.total > data.scrape.done then
        line = "Reading bills… " .. data.scrape.done .. " of " .. data.scrape.total
    else
        line = table.concat({
            fmt.count(t.count, "bill"),
            (fmt.money(t.total, "INR") or "–") .. " billed",
            (fmt.money(t.outstanding, "INR") or "–") .. " outstanding",
            t.overdue .. " overdue",
        }, " · ")
    end
    local row = {
        align = "center", gap = "md", width = "fill",
        ui.container { width = { portion = 3 }, ui.text { value = line, size = "sm", tone = "muted" } },
    }
    if control then
        table.insert(row, ui.container { width = { portion = 1 }, control })
    end
    return ui.column {
        gap = "sm", width = "fill",
        ui.divider(),
        ui.row(row),
    }
end

-- The groupings the Cards view offers.
local GROUPINGS = {
    { value = "amount", label = "Group by amount" },
    { value = "status", label = "Group by status" },
    { value = "category", label = "Group by category" },
    { value = "month", label = "Group by month" },
}

local STATUS_ORDER = { "Overdue", "Unpaid", "Partly paid", "Paid", "Needs review" }

-- Explicit groups for the amount and status groupings, in a meaningful order.
local function groups_for(grouping, entries, now)
    local buckets, order = {}, {}
    if grouping == "amount" then
        for index, band in ipairs(bill.BANDS) do
            buckets[index] = { id = band.id, title = band.title, ids = {} }
            order[#order + 1] = index
        end
        for _, e in ipairs(entries) do
            local band = e.fields and e.fields.band
            if band and buckets[band] then table.insert(buckets[band].ids, e.id) end
        end
    else
        for index, name in ipairs(STATUS_ORDER) do
            buckets[name] = { id = "status-" .. index, title = name, ids = {} }
            order[#order + 1] = name
        end
        for _, e in ipairs(entries) do
            if e.fields and e.fields.vendor then
                table.insert(buckets[bill.state(e.fields, now)].ids, e.id)
            end
        end
    end
    local groups = {}
    for _, key in ipairs(order) do
        if #buckets[key].ids > 0 then table.insert(groups, buckets[key]) end
    end
    return groups
end

local scrape = {
    version = 3,
    fields = bill.FIELDS,
    wants = bill.wants,
    run = bill.read,
}

local cards = {
    id = "bill-cards",
    title = "Bill cards",
    icon = "spreadsheet",
    matches = function(ctx) return bills_score(ctx) and 80 or 0 end,
    init = function(ctx) return { grouping = "amount" } end,
    update = function(state, act)
        if act.type == "group" and act.value then state.grouping = act.value end
        return state
    end,
    render = function(state, data)
        local spec = {
            title = "fields.vendor",
            subtitle = "fields.invoice",
            image = "entry",
            tile = "lg",
            sort = { by = "fields.total", dir = "asc" },
            fields = {
                { field = "fields.status", label = "Status", rules = bill.STATUS_RULES },
                { field = "fields.total", label = "Amount", format = "money", currency = "INR" },
                { field = "fields.balance", label = "Balance", format = "money", currency = "INR",
                  rules = bill.BALANCE_RULES },
                { field = "fields.due", label = "Due", format = "day", rules = { bill.OVERDUE_RULE } },
            },
        }
        if state.grouping == "category" then
            spec.group_by = "fields.category"
        elseif state.grouping == "month" then
            spec.group_by = { field = "fields.date", bucket = "month" }
        else
            spec.groups = groups_for(state.grouping, data.entries, data.now)
        end
        return ui.column {
            gap = "md", width = "fill", height = "fill", padding = "sm",
            ui.cards(spec),
            bottom_bar(data, ui.select {
                id = "grouping", value = state.grouping, options = GROUPINGS,
                on_select = { type = "group" },
            }),
        }
    end,
    scrape = scrape,
}

local list = {
    id = "bill-table",
    title = "Bill table",
    icon = "rows",
    matches = function(ctx) return bills_score(ctx) and 75 or 0 end,
    init = function(ctx) return {} end,
    render = function(state, data)
        return ui.column {
            gap = "md", width = "fill", height = "fill", padding = "sm",
            ui.table {
                sort = { by = "fields.date", dir = "desc" },
                columns = {
                    { field = "name", label = "File", width = 3 },
                    { field = "fields.vendor", label = "Vendor", width = 3 },
                    { field = "fields.invoice", label = "Reference", width = 2 },
                    { field = "fields.category", label = "Category", width = 2 },
                    { field = "fields.date", label = "Billed", format = "day", width = 2 },
                    { field = "fields.due", label = "Due", format = "day", width = 2, rules = { bill.OVERDUE_RULE } },
                    { field = "fields.total", label = "Amount", format = "money", currency = "INR", align = "end", width = 2 },
                    { field = "fields.balance", label = "Balance", format = "money", currency = "INR", align = "end", width = 2,
                      rules = bill.BALANCE_RULES },
                    { field = "fields.status", label = "Status", width = 2, rules = bill.STATUS_RULES },
                },
            },
            bottom_bar(data),
        }
    end,
    scrape = scrape,
}

return { views = { cards, list } }
