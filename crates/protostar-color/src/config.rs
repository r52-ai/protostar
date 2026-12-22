// SPDX-License-Identifier: MIT OR Apache-2.0
//! The comp's OCIO config: what it names, and the transforms it makes.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ocio::{Config, TransformDirection};

use crate::transform::Transform;
use crate::{ColourError, Result};

/// The OCIO built-in config that `builtin:aces-cg` names: the ACES 2.0 CG
/// config. Pinned, so a comp looks the same after the `ocio` crate updates
/// its `cg-config-latest`.
pub const BUILTIN_ACES_CG: &str = "cg-config-v4.0.0_aces-v2.0_ocio-v2.5";

/// The view ProtoStar starts in with a built-in config: the display's
/// encoding and no tone mapping, as ACEScg comps are judged in Nuke and
/// Houdini (ADR 0053).
const PLAIN_VIEW: &str = "Un-tone-mapped";

/// One colour space of the config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceInfo {
    pub name: String,
    pub aliases: Vec<String>,
    pub family: String,
    /// `scene-linear`, `log`, `sdr-video` and so on; empty when the config
    /// doesn't say.
    pub encoding: String,
    /// Data, such as normals or IDs, that no transform should touch.
    pub is_data: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Key {
    Convert(String, String),
    View { from: String, display: String, view: String, inverse: bool },
}

/// A loaded OCIO config and the transforms made from it so far.
pub struct Colour {
    spec: String,
    revision: Option<(u64, std::time::SystemTime)>,
    config: Config,
    pub(crate) cube: Mutex<Option<crate::cube::Cube>>,
    made: Mutex<HashMap<Key, Arc<Transform>>>,
}

impl std::fmt::Debug for Colour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Colour").field("spec", &self.spec).finish_non_exhaustive()
    }
}

fn file_revision(spec: &str) -> Option<(u64, std::time::SystemTime)> {
    if spec.starts_with("builtin:") {
        return None;
    }
    let meta = std::fs::metadata(spec).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl Colour {
    /// File version loaded by this config. Built-in configs are pinned by spec.
    #[must_use]
    pub fn revision(&self) -> Option<(u64, std::time::SystemTime)> {
        self.revision
    }

    #[must_use]
    pub fn is_current(&self) -> bool {
        self.revision == file_revision(&self.spec)
    }

    /// Loads the config a comp names: `builtin:aces-cg`, another OCIO
    /// built-in as `builtin:<name>` (such as
    /// `builtin:studio-config-v4.0.0_aces-v2.0_ocio-v2.5`), or the path of
    /// an `.ocio` or `.ocioz` file.
    pub fn load(spec: &str) -> Result<Self> {
        let revision = file_revision(spec);
        let config = match spec.strip_prefix("builtin:") {
            Some("aces-cg") => Config::create_from_builtin_config(BUILTIN_ACES_CG),
            Some(name) => Config::create_from_builtin_config(name),
            None => Config::create_from_file(spec),
        }
        .map_err(|e| ColourError(format!("can't load the OCIO config {spec}: {e}")))?;
        Ok(Self { spec: spec.to_owned(), revision, config, cube: Mutex::new(None), made: Mutex::new(HashMap::new()) })
    }

    /// What the comp named, as given to [`Self::load`].
    #[must_use]
    pub fn spec(&self) -> &str {
        &self.spec
    }

    /// The `ocio` config, for what this crate doesn't wrap.
    #[must_use]
    pub fn config(&self) -> &Config {
        &self.config
    }

    /// The colour space a name, alias or role stands for, by its own name.
    #[must_use]
    pub fn resolve(&self, name: &str) -> Option<&str> {
        self.config.get_color_space(name).map(|cs| cs.name())
    }

    /// The colour space a role names, such as `scene_linear`.
    #[must_use]
    pub fn role(&self, role: &str) -> Option<&str> {
        let name = self.config.role_color_space(role);
        (!name.is_empty()).then_some(name)
    }

    /// The active colour spaces, in the config's order.
    #[must_use]
    pub fn spaces(&self) -> Vec<SpaceInfo> {
        (0..self.config.num_color_spaces())
            .filter_map(|i| self.config.get_color_space(self.config.color_space_name_by_index(i)))
            .map(|cs| SpaceInfo {
                name: cs.name().to_owned(),
                aliases: cs.aliases().to_vec(),
                family: cs.family().to_owned(),
                encoding: cs.encoding().to_owned(),
                is_data: cs.is_data(),
            })
            .collect()
    }

    /// The OCIO `encoding` of colour space `name` (`scene-linear`, `log`,
    /// `sdr-video` and so on); empty when the config doesn't say or has no
    /// such space.
    #[must_use]
    pub fn encoding(&self, name: &str) -> String {
        let name = self.resolve(name).unwrap_or(name);
        self.config.get_color_space(name).map(|cs| cs.encoding().to_owned()).unwrap_or_default()
    }

    /// The active displays, in the config's order.
    #[must_use]
    pub fn displays(&self) -> Vec<String> {
        (0..self.config.num_displays()).map(|i| self.config.display(i)).collect()
    }

    /// The views of a display, in the config's order.
    #[must_use]
    pub fn views(&self, display: &str) -> Vec<String> {
        (0..self.config.num_views(display)).map(|i| self.config.view(display, i)).collect()
    }

    #[must_use]
    pub fn default_display(&self) -> String {
        self.config.default_display()
    }

    /// The view to start in: for a built-in config `Un-tone-mapped`, and
    /// for a studio's own file the one it says.
    #[must_use]
    pub fn default_view(&self, display: &str) -> String {
        if self.spec.starts_with("builtin:") && self.config.has_view(display, PLAIN_VIEW) {
            return PLAIN_VIEW.to_owned();
        }
        self.config.default_view(display)
    }

    /// From one colour space to another (names, aliases or roles).
    pub fn convert(&self, from: &str, to: &str) -> Result<Arc<Transform>> {
        let from = self.space(from)?;
        let to = self.space(to)?;
        self.made(Key::Convert(from.clone(), to.clone()), || Ok(self.config.get_processor(&from, &to)?))
    }

    /// From a colour space to a display through one of its views, as the
    /// viewer and Write do.
    pub fn view(&self, from: &str, display: &str, view: &str) -> Result<Arc<Transform>> {
        self.display_view(from, display, view, false)
    }

    /// The inverse of [`Self::view`]: from display values back to `to`.
    pub fn inverse_view(&self, to: &str, display: &str, view: &str) -> Result<Arc<Transform>> {
        self.display_view(to, display, view, true)
    }

    fn display_view(&self, space: &str, display: &str, view: &str, inverse: bool) -> Result<Arc<Transform>> {
        let space = self.space(space)?;
        if !self.config.has_view(display, view) {
            return Err(ColourError(format!("the display {display} has no view {view}")));
        }
        let key = Key::View { from: space.clone(), display: display.to_owned(), view: view.to_owned(), inverse };
        let direction = if inverse { TransformDirection::Inverse } else { TransformDirection::Forward };
        self.made(key, || Ok(self.config.get_display_view_processor_dir(&space, display, view, direction)?))
    }

    fn space(&self, name: &str) -> Result<String> {
        self.resolve(name)
            .map(str::to_owned)
            .ok_or_else(|| ColourError(format!("the OCIO config has no colour space {name}")))
    }

    fn made(&self, key: Key, make: impl FnOnce() -> Result<ocio::Processor>) -> Result<Arc<Transform>> {
        let mut made = self.made.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(t) = made.get(&key) {
            return Ok(Arc::clone(t));
        }
        let t = Arc::new(Transform::new(make()?));
        made.insert(key, Arc::clone(&t));
        Ok(t)
    }
}
