// SPDX-License-Identifier: MIT OR Apache-2.0
//! The native half of the Python client (ADR 0051): a link that takes one
//! request as JSON text and gives its envelope, from a session of its own
//! or from the app. Everything a script sees is in `protostar/*.py`, whose
//! methods are generated from the requests' schema.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::Mutex;

use protostar_commands::{Device, Session};
use protostar_mcp::control::{self, PYTHON};
use pyo3::exceptions::{PyConnectionError, PyValueError};
use pyo3::prelude::*;
use serde_json::Value as Json;

/// What answers.
enum End {
    Own(Box<Session>),
    App(BufReader<TcpStream>),
}

impl End {
    fn send(&mut self, request: &str) -> PyResult<String> {
        // Through a value, so that what reaches the app is always one line.
        let request: Json =
            serde_json::from_str(request).map_err(|e| PyValueError::new_err(format!("not a JSON request: {e}")))?;
        match self {
            End::Own(s) => Ok(s.handle(request, PYTHON).to_string()),
            End::App(app) => {
                let gone = |e: String| PyConnectionError::new_err(format!("ProtoStar has closed{e}"));
                writeln!(app.get_mut(), "{request}").map_err(|e| gone(format!(": {e}")))?;
                let mut line = String::new();
                match app.read_line(&mut line) {
                    Ok(0) => Err(gone(String::new())),
                    Ok(_) => Ok(line),
                    Err(e) => Err(gone(format!(": {e}"))),
                }
            }
        }
    }
}

/// A line to a session: this process's own, or the running app's.
#[pyclass(frozen)]
struct Link(Mutex<Option<End>>);

#[pymethods]
impl Link {
    /// A new session with an empty comp, in this process.
    #[staticmethod]
    #[pyo3(signature = (node_paths, recipe_paths, device, lessons=None, allow_lessons=false))]
    fn own(
        py: Python<'_>,
        node_paths: Vec<PathBuf>,
        recipe_paths: Vec<PathBuf>,
        device: &str,
        lessons: Option<PathBuf>,
        allow_lessons: bool,
    ) -> PyResult<Self> {
        let device: Device = device.parse().map_err(|e| PyValueError::new_err(format!("device: {e}")))?;
        let session = py.detach(|| {
            let mut s = Session::new(protostar_nodes::registry_with(&node_paths)?);
            s.set_device(device);
            s.set_recipe_paths(recipe_paths);
            s.keep_lessons_in(lessons.or_else(protostar_commands::library::default_folder));
            s.allow_lessons = allow_lessons;
            Ok(s)
        });
        let session = session.map_err(|e: String| PyValueError::new_err(e))?;
        Ok(Self(Mutex::new(Some(End::Own(Box::new(session))))))
    }

    /// The app that wrote the control file at `control`, or this user's.
    #[staticmethod]
    fn app(py: Python<'_>, control: Option<PathBuf>) -> PyResult<Self> {
        let path = control.or_else(control::default_path);
        let app = py.detach(|| path.and_then(|p| control::attach_named(&p, PYTHON)));
        let app = app.ok_or_else(|| PyConnectionError::new_err("ProtoStar isn't running, or can't be reached"))?;
        Ok(Self(Mutex::new(Some(End::App(app)))))
    }

    /// Sends one request and waits for its envelope; other threads run on.
    fn send(&self, py: Python<'_>, request: &str) -> PyResult<String> {
        py.detach(|| {
            let mut end = self.0.lock().map_err(|_| PyValueError::new_err("an earlier request broke this session"))?;
            end.as_mut().ok_or_else(|| PyValueError::new_err("this comp is closed"))?.send(request)
        })
    }

    /// Waits for render jobs, then lets go.
    fn close(&self, py: Python<'_>) {
        py.detach(|| {
            if let Ok(mut end) = self.0.lock()
                && let Some(End::Own(mut s)) = end.take()
            {
                s.wait_jobs();
            }
        });
    }
}

/// The JSON Schema of every request, as `protostar schema` prints it.
#[pyfunction]
fn schema() -> String {
    protostar_commands::schema().to_string()
}

#[pymodule]
fn _native(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<Link>()?;
    m.add_function(wrap_pyfunction!(schema, m)?)
}
