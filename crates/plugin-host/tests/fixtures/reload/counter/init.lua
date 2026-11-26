local count = (count or 0) + 1
log.info(tostring(count))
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
