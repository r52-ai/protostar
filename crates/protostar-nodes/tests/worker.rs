// SPDX-License-Identifier: MIT OR Apache-2.0
//! Renders on the worker as the app will make them (ADR 0042): the engine,
//! the registry, the OCIO config and the GPU executor shared with the
//! worker's thread, a copy of the comp with each job, the image left on
//! the GPU. A burst of changes ends in the newest one's image.

use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use protostar_color::Colour;
use protostar_engine::{Engine, Rect, Request, Result, Stop, Worker};
use protostar_gpu::{Gpu, GpuExecutor, GpuImage};
use protostar_graph::{Comp, Id, Plain, Registry};
use protostar_nodes::testing::Bench;

struct Shared {
    registry: Registry,
    engine: Engine,
    colour: Colour,
    exec: GpuExecutor,
}

fn job(shared: &Arc<Shared>, comp: Comp, node: Id) -> impl FnOnce(&Stop) -> Result<GpuImage> + Send + 'static {
    let shared = Arc::clone(shared);
    move |stop: &Stop| {
        let req = Request {
            comp: &comp,
            registry: &shared.registry,
            colour: &shared.colour,
            node,
            output: "out",
            frame: 1001.0,
            region: None,
            layers: Some(&["rgba"]),
            stop: Some(stop),
            proxy: protostar_engine::Proxy::Full,
        };
        shared.exec.render_on_gpu(&shared.engine, &req)
    }
}

#[test]
fn a_burst_of_changes_ends_in_the_newest() {
    let gpu = match Gpu::open() {
        Ok(g) => g,
        Err(e) => {
            eprintln!("skipped: {e}");
            return;
        }
    };
    let exec = protostar_nodes::gpu::executor(gpu);
    let mut bench = Bench::new();
    let ramp = bench.pattern("ramp:2000x1000");
    let grade = bench.add("protostar.grade@1", Some(ramp));
    let Bench { mut comp, registry, engine, colour } = bench;
    let shared = Arc::new(Shared { registry, engine, colour, exec });

    let (tx, rx) = mpsc::channel();
    let worker = Worker::new(Duration::ZERO, move || tx.send(()).unwrap());
    let mut last = 0;
    for i in 0..20 {
        let g = 1.0 + f64::from(i) * 0.1;
        comp.set_param(
            &shared.registry,
            grade,
            "gain",
            protostar_graph::ParamValue::constant(Plain::floats([g, g, g, 1.0])),
        )
        .unwrap();
        last = worker.submit(job(&shared, comp.clone(), grade));
    }
    let image = loop {
        rx.recv_timeout(Duration::from_secs(30)).expect("a result in time");
        if let Some((n, image)) = worker.take()
            && n == last
        {
            break image.unwrap();
        }
    };
    assert!(!worker.busy());
    assert_eq!(image.info.layers.len(), 1);
    // The worker rendered the newest comp: rendering it here finds every
    // tile cached, and the pixels are the CPU's.
    let r = Rect::new(100, 10, 101, 11);
    let req = Request {
        comp: &comp,
        registry: &shared.registry,
        colour: &shared.colour,
        node: grade,
        output: "out",
        frame: 1001.0,
        region: None,
        layers: Some(&["rgba"]),
        stop: None,
        proxy: protostar_engine::Proxy::Full,
    };
    let again = shared.exec.render(&shared.engine, &req).unwrap();
    assert_eq!(again.stats.tiles_rendered, 0, "{:?}", again.stats);
    let (g, c) = (again.pixels("rgba", r), shared.engine.render(&req).unwrap().pixels("rgba", r));
    assert!((0..4).all(|s| (g[0][s] - c[0][s]).abs() <= 1e-3 * c[0][s].abs().max(1.0)), "{g:?} against {c:?}");
    assert!((c[0][3] - 1.0).abs() < 1e-6 && c[0][0] > 0.0, "{c:?}");
}
