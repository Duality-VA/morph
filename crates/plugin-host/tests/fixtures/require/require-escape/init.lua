local function try(name)
  local ok, err = pcall(require, name)
  log.info(name .. " => " .. tostring(ok) .. ":" .. tostring(err))
end
try("../x")
try("/x")
try("lfs")
try("socket.core")
try("views.missing")
return { views = {} }