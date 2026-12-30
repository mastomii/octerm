# Octerm terminal patch

Based on [vt100 0.18.1](https://crates.io/crates/vt100/0.18.1), MIT licensed.
This directory includes the crate source and license. The manifest omits
upstream development dependencies and adds Unicode emoji properties.

Octerm keeps emoji sequences in a single two-column cell across input reads.
Control sequences break joining. When a narrow base widens at the last
column, the parser moves it before scrolling can discard its original row.
Each cell stays 32 bytes, with inline storage up to 15 UTF-8 bytes and a
bounded allocation for longer sequences up to 63 bytes.

Changes are confined to cell storage, screen placement, control boundaries
and a borrow in row formatting. Run the terminal tests in the parent project
when updating the crate.
