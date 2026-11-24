local names = { "io", "os", "debug", "coroutine", "dofile", "loadfile", "load", "collectgarbage", "rawset", "rawget", "warn" }
for _, name in ipairs(names) do log.info(name .. "=" .. type(_G[name])) end
log.info("package=" .. type(package))
log.info("string_dump=" .. type(string.dump))
log.info("string=" .. type(string) .. " table=" .. type(table) .. " math=" .. type(math) .. " utf8=" .. type(utf8))
log.info("host=" .. type(host) .. " v=" .. host.api_version .. " platform=" .. host.platform)
print("printed", 42, true)
return { views = {} }