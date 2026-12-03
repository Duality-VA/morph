-- Material icon choice for files and folders. Every name here has an SVG in
-- the plugin's assets/ folder, copied from the Material Icon Theme pack.
local icons = {}

local folders = {
    src = "folder-src", source = "folder-src", sources = "folder-src",
    crates = "folder-rust", rust = "folder-rust",
    doc = "folder-docs", docs = "folder-docs", documentation = "folder-docs",
    test = "folder-test", tests = "folder-test", spec = "folder-test", specs = "folder-test",
    fixtures = "folder-test", e2e = "folder-test",
    config = "folder-config", configs = "folder-config", settings = "folder-config",
    scripts = "folder-scripts", bin = "folder-scripts",
    packaging = "folder-packages", packages = "folder-packages", vendor = "folder-packages",
    plugins = "folder-plugin", plugin = "folder-plugin", extensions = "folder-plugin",
    target = "folder-target", build = "folder-target", out = "folder-target",
    dist = "folder-dist", release = "folder-dist",
    [".git"] = "folder-git", worktrees = "folder-git",
    [".github"] = "folder-github",
    assets = "folder-images", images = "folder-images", img = "folder-images",
    icons = "folder-svg", svg = "folder-svg",
    resources = "folder-resource", res = "folder-resource",
    fonts = "folder-font", font = "folder-font",
    themes = "folder-theme", theme = "folder-theme",
    vm = "folder-vm", windows = "folder-windows", linux = "folder-linux",
    tools = "folder-tools", utils = "folder-tools",
    lua = "folder-lua", ci = "folder-ci", [".circleci"] = "folder-ci",
    examples = "folder-examples", example = "folder-examples", demo = "folder-examples",
    tmp = "folder-temp", temp = "folder-temp",
    node_modules = "folder-node", [".vscode"] = "folder-vscode",
    lib = "folder-lib", app = "folder-app", core = "folder-core",
    home = "folder-home", templates = "folder-template", starters = "folder-template",
    hooks = "folder-hook", shared = "folder-shared", common = "folder-shared",
}

local exact = {
    makefile = "makefile", ["gnumakefile"] = "makefile",
    ["cargo.toml"] = "rust", ["cargo.lock"] = "lock", ["flake.lock"] = "lock",
    ["package-lock.json"] = "lock", ["yarn.lock"] = "lock",
    ["flake.nix"] = "nix", ["dockerfile"] = "docker",
    [".gitignore"] = "git", [".gitattributes"] = "git", [".gitmodules"] = "git",
    [".editorconfig"] = "editorconfig", ["agents.md"] = "robot",
    license = "license", ["license.md"] = "license", ["license.txt"] = "license",
    ["readme.md"] = "readme", readme = "readme",
    ["changelog.md"] = "changelog", changelog = "changelog",
}

local extensions = {
    rs = "rust", lua = "lua", md = "markdown", markdown = "markdown",
    toml = "toml", json = "json", yaml = "yaml", yml = "yaml", nix = "nix", lock = "lock",
    js = "javascript", mjs = "javascript", cjs = "javascript", ts = "typescript",
    py = "python", html = "html", htm = "html", css = "css", svg = "svg",
    png = "image", jpg = "image", jpeg = "image", gif = "image", webp = "image", ico = "image",
    pdf = "pdf", xml = "xml", ps1 = "powershell", sh = "console", bash = "console", zsh = "console",
    log = "log", zip = "zip", gz = "zip", tar = "zip", xz = "zip", ["7z"] = "zip",
    csv = "table", tsv = "table", xlsx = "table", ods = "table",
    pem = "key", key = "key", ini = "settings", cfg = "settings", conf = "settings",
}

-- The asset path for an entry-like table with `name`, `kind` and `ext`.
function icons.for_entry(entry)
    local name = string.lower(entry.name or "")
    if entry.kind == "dir" then
        return "assets/" .. (folders[name] or "folder-base") .. ".svg"
    end
    local icon = exact[name] or extensions[string.lower(entry.ext or "")]
    return "assets/" .. (icon or "document") .. ".svg"
end

-- The asset path for a "/"-separated path from git; a trailing slash is a folder.
function icons.for_path(path)
    local is_dir = string.sub(path, -1) == "/"
    local trimmed = is_dir and string.sub(path, 1, -2) or path
    local name = string.match(trimmed, "([^/]+)$") or trimmed
    local ext = is_dir and "" or (string.match(name, "%.([^%.]+)$") or "")
    return icons.for_entry({ name = name, kind = is_dir and "dir" or "file", ext = ext })
end

return icons
