local first = require("views.cards")
local second = require("views.cards")
log.info("ok=" .. tostring(first == second) .. " loads=" .. tostring(_G.__cards_loads))
return { views = {} }