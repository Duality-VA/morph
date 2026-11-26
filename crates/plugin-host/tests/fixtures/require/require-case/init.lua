local ok, err = pcall(require, "Views.Cards")
log.info(tostring(ok) .. ":" .. tostring(err))
return {
    views = {
        {
            id = "default",
            title = "Default",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
