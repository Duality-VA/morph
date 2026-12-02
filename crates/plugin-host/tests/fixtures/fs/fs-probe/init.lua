local function wrap(value, err)
    if value == nil and err ~= nil then
        return { code = err.code, message = err.message }
    end
    return { value = value }
end

local function zlib_result(out, used)
    if out == nil then
        return { code = used and used.code, message = used and used.message }
    end
    return { out = out, used = used }
end

return {
    views = {
        {
            id = "probe",
            title = "Probe",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
    list = function(id, opts)
        return wrap(fs.list(id, opts))
    end,
    stat = function(id)
        return wrap(fs.stat(id))
    end,
    read = function(id, opts)
        local bytes, eof = fs.read(id, opts)
        if bytes == nil then
            return wrap(nil, eof)
        end
        return { bytes = bytes, eof = eof }
    end,
    count = function(id, opts)
        return wrap(fs.count(id, opts))
    end,
    find = function(id, pattern, opts)
        return wrap(fs.find(id, pattern, opts))
    end,
    doc_read = function(id, opts)
        return wrap(doc.read(id, opts))
    end,
    doc_three = function(id)
        local first = doc.read(id, {})
        local second = doc.read(id, {})
        local third, err = doc.read(id, {})
        return {
            first = first ~= nil,
            second = second ~= nil,
            third = third ~= nil and third.kind or (err and err.code),
        }
    end,
    doc_parse = function(text)
        return { value = doc.parse_date(text) }
    end,
    hash_sha1 = function(text)
        return wrap(hash.sha1(text))
    end,
    hash_sha256 = function(text)
        return wrap(hash.sha256(text))
    end,
    hash_md5 = function(text)
        return wrap(hash.md5(text))
    end,
    hash_many = function(count, size)
        local out = {}
        local text = string.rep("a", size)
        for i = 1, count do
            local hex, err = hash.sha256(text)
            out[i] = hex ~= nil and #hex or (err and err.code)
        end
        return out
    end,
    hash_slow = function()
        local text = string.rep("a", 4 * 1024 * 1024)
        for _ = 1, 4 do
            hash.sha256(text)
        end
        local total = 0
        for i = 1, 20000000 do
            total = total + i
        end
        return total
    end,
    git_blob = function(content)
        local header = "blob " .. #content .. "\0"
        return wrap(hash.sha1(header .. content))
    end,
    zlib_inflate = function(text, opts)
        return zlib_result(zlib.inflate(text, opts))
    end,
    zlib_inflate_raw = function(text, opts)
        return zlib_result(zlib.inflate_raw(text, opts))
    end,
    missing = function()
        return fs.not_a_function
    end,
}
