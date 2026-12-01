//! The Phase 3 gate (docs/phases/phase-3-review.md): the speed budgets on a
//! 90-minute service whose sermon has 1,500 lines (`budgets`), boundary
//! changes that never lose text (`boundaries`), and kill tests during the
//! Transcript page's edits (`kill`), over one shared fixture (`fixture`).
//! `tools/gate/phase3.sh` runs them with the browser's half and prints the
//! gate's table.

mod boundaries;
mod budgets;
mod fixture;
mod kill;
