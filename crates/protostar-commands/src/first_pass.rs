// SPDX-License-Identifier: MIT OR Apache-2.0
//! A recipe knob's `first_pass` (recipe-format.md, Analysis functions): an
//! expression in the expression language ([`protostar_graph::expr`]) whose
//! names are the recipe's slots, and which may call the analysis functions
//! to measure their footage, as in `screen_colour(plate)`.

use protostar_graph::expr::{Env, Fault, FaultKind, Ref, parse_with};

pub use protostar_graph::expr::Val;

use crate::analysis::FUNCTIONS;

/// What an analysis function call is answered by: its name and arguments.
pub type Call<'a> = dyn FnMut(&str, &[Val]) -> Result<Val, String> + 'a;

struct Slots<'a, 'b> {
    call: &'a mut Call<'b>,
    depth: usize,
}

fn no_parameters() -> Fault {
    Fault::new(FaultKind::Param, "a first pass measures slots; it can't read parameters")
}

impl Env for Slots<'_, '_> {
    fn value(&mut self, r: &Ref, _: Option<f64>) -> Result<Val, Fault> {
        match &r.path[..] {
            [slot] => Ok(Val::Slot(slot.clone())),
            _ => Err(no_parameters()),
        }
    }

    fn keys(&mut self, _: &Ref) -> Result<Vec<f64>, Fault> {
        Err(no_parameters())
    }

    /// A first pass is of the whole shot.
    fn frame(&self) -> f64 {
        0.0
    }

    fn call(&mut self, name: &str, args: &[Val]) -> Result<Val, Fault> {
        (self.call)(name, args).map_err(|e| Fault::new(FaultKind::Type, e))
    }

    fn depth(&mut self) -> &mut usize {
        &mut self.depth
    }
}

/// Evaluates a first-pass expression; analysis functions go to `call`.
///
/// # Errors
/// When it isn't an expression or fails, saying where.
pub fn eval(src: &str, call: &mut Call<'_>) -> Result<Val, String> {
    let e = parse_with(src, &FUNCTIONS).map_err(|f| f.to_string())?;
    match e.eval(&mut Slots { call, depth: 0 }).map_err(|f| f.to_string())? {
        Val::Slot(s) => Err(format!("{s} is a slot, not a value")),
        v => Ok(v),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Result<Val, String> {
        eval(src, &mut |name, args| match (name, args) {
            ("noise_level", [Val::Slot(s)]) if s == "plate" => Ok(Val::List(vec![0.01, 0.02, 0.03])),
            ("screen_evenness", [Val::Slot(_)]) => Ok(Val::Num(0.5)),
            _ => Err(format!("{name} can't measure that")),
        })
    }

    #[test]
    fn arithmetic_brackets_and_functions() {
        assert_eq!(run("0.6 + 0.4 * screen_evenness(plate)"), Ok(Val::Num(0.8)));
        assert_eq!(run("clamp(5, 0, 2)"), Ok(Val::Num(2.0)));
        assert_eq!(run("noise_level(plate) * 100"), Ok(Val::List(vec![1.0, 2.0, 3.0])));
        let Ok(Val::Num(m)) = run("mean(noise_level(plate)) / max(0.01, 0.0001)") else { panic!() };
        assert!((m - 2.0).abs() < 1e-12);
        assert_eq!(run("screen_evenness(plate) > 0.4 ? 1 : 2"), Ok(Val::Num(1.0)));
    }

    #[test]
    fn mistakes_say_what_is_wrong() {
        for (src, says) in [
            ("plate + 1", "is a slot"),
            ("plate", "is a slot"),
            ("nope(plate)", "isn't a function"),
            ("noise_level(back)", "can't measure"),
            ("Key.clip_white", "can't read parameters"),
            ("1 +", "character 4"),
        ] {
            let e = run(src).unwrap_err();
            assert!(e.contains(says), "{src}: {e}");
        }
    }
}
