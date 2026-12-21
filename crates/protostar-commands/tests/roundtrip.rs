// SPDX-License-Identifier: MIT OR Apache-2.0
//! A comp reads back as it was written, to the last bit of every number.

use protostar_commands::Session;
use protostar_graph::Comp;
use serde_json::json;

#[test]
fn every_number_reads_back_as_it_was_written() {
    let (reg, _) = protostar_nodes::standard();
    let mut s = Session::new(reg);
    s.journal = false;
    let id = s.handle(json!({"cmd": "node.add", "type": "protostar.grade@1"}), "cli")["result"]["id"].clone();
    // Values whose shortest decimals need exact reading.
    let mut x = 0.1_f64;
    for _ in 0..500 {
        x = (x * 1.7 + 0.013).fract();
        let r = s.handle(json!({"cmd": "param.set", "node": id, "param": "gain", "value": [x, x, x, 1.0]}), "cli");
        assert_eq!(r["ok"], json!(true), "{r}");
        let back = Comp::from_text(&s.comp().to_text()).unwrap();
        assert_eq!(back.document(), s.comp().document(), "{x:?}");
    }
}
