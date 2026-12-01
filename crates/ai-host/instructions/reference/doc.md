# `doc`

The document reader namespace arrives with the Readers checkpoint. Until then
this topic documents only the fallback `peek_file` behaviour:

`peek_file` returns `kind = "text"` and the first 2 KiB for a file that is valid
UTF-8 without a NUL byte, and `kind = "unknown"` with the size otherwise.

When the namespace lands, this topic will document doc.read and
doc.parse_date, their bounds and their error codes.
