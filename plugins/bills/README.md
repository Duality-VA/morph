# Bills

Excel bills shown two ways, from one scraper.

## Views

- **Bill cards**: one card per bill with a preview of its sheet, vendor, reference,
  amount, balance, due date and status, grouped by amount band, status, category or
  month (a select in the bottom bar switches the grouping).
- **Bill table**: file, vendor, reference, category, billed and due dates, amount,
  balance and status, sortable by any column.

Both end with a bottom bar of totals: the bill count, total billed, outstanding amount
and how many bills are overdue. Colour marks one thing only, a bill with a balance
past its due date.

## How it works

`views/bill.lua` reads each workbook with `doc.read`, finds the labelled cells
(`Invoice No`, `Invoice Date`, `Due Date`, `Category`, `Total`, `Amount Paid`,
`Balance Due`, `Status`) and returns them as fields; both views use that one scraper.
It reads **this layout only**, so it is meant for the sample bills in
[`examples/bills/`](../../examples/bills/README.md). Point it at other spreadsheets and
the views show only what they contain; adapt the labels in `views/bill.lua`.

`matches` scores the views for a folder of spreadsheets named like bills (or a
folder called "bills"). Cards score 80 and the table 75, so cards open first.
