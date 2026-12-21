// SPDX-License-Identifier: MIT OR Apache-2.0
//! Multiply: its cases.

use protostar_nodes::testing::run_cases;

#[test]
fn cases() {
    let fails = run_cases("multiply", "protostar.multiply@1");
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
