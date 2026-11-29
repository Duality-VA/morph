-- The hung module. The e2e test points the bounded-read hook at this file, so
-- reading it blocks the Plugin_Worker for several seconds.
return { loaded = true }
