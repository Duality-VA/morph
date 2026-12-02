# Projects

A table of the git projects in the folder: their branch, short commit, the
last commit's time and message, and whether the working tree is dirty.

It reads only git's own files through `fs` and `hash`, so no git program runs
and nothing touches the network. The manifest declares `hidden_entries`
because `.git` is hidden, on Linux by its leading dot and on Windows by the
attribute git sets.

Dirty is `yes`, `no` or `?`. `?` means the example could not be sure: a git
directory outside the folder, a damaged or split index, more than 500
tracked files, a symbolic link or submodule entry, content filters, or a read
cap reached. It says `no` only when every tracked entry matched.

It does not show untracked files, staged-only changes, or how far the branch is
ahead or behind.
