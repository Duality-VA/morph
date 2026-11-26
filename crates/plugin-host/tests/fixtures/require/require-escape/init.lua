local function try(name)
  local ok, err = pcall(require, name)
  log.info(name .. " => " .. tostring(ok) .. ":" .. tostring(err))
end
try("../x")
try("/x")
try("lfs")
try("socket.core")
try("views.missing")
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