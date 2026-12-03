# Bills examples

Sixteen invented bills in the layout the [Bills plugin](../../plugins/bills/README.md)
reads: a vendor, labelled header cells (invoice number and date, due date, category),
line items, and labelled totals (subtotal, GST, total, amount paid, balance due,
status). Every file has the same structure, so grouping, sorting and the totals bar
make sense.

## Try it

1. Start Morph (`make run`, or the release binary with the plugins installed; see the
   [README](../../README.md#running-the-downloaded-binary)).
2. Open `examples/bills/sample-bills/` in Morph.
3. **Bill cards** opens first; switch to **Bill table** in the view switcher.

The vendors, references and amounts are made up. Bills with money owed past their due
date show as *Overdue*, so that state appears as the dates pass.
