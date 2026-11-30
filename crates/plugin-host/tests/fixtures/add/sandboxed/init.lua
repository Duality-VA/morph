assert(os == nil, "os is available")
assert(io == nil, "io is available")
assert(dofile == nil, "dofile is available")
assert(loadfile == nil, "loadfile is available")
assert(package == nil, "package is available")

return {
    views = {
        {
            id = "probe",
            title = "Probe",
            matches = function(ctx) return 20 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
