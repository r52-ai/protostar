// SPDX-License-Identifier: MIT OR Apache-2.0
//! Port types and the table of which connections are allowed (data model,
//! Ports and types; ADR 0005).

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a port carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum PortType {
    /// Layers of channels, with windows and a colour space.
    Image,
    /// One channel, 0 to 1, used to limit an effect.
    Mask,
    /// One channel, the result of keying or roto.
    Matte,
    /// Deep samples per pixel (after version 1).
    Deep,
    /// A camera's transform and lens over time (after version 1).
    Camera,
    /// Cards and meshes for 3D (after version 1).
    Geometry,
    /// Numbers and other non-image values.
    Data,
}

impl PortType {
    pub const ALL: [PortType; 7] = [
        PortType::Image,
        PortType::Mask,
        PortType::Matte,
        PortType::Deep,
        PortType::Camera,
        PortType::Geometry,
        PortType::Data,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PortType::Image => "image",
            PortType::Mask => "mask",
            PortType::Matte => "matte",
            PortType::Deep => "deep",
            PortType::Camera => "camera",
            PortType::Geometry => "geometry",
            PortType::Data => "data",
        }
    }

    /// Whether an input of this type accepts a connection from an output of
    /// type `from`. This is the data model's table, and nothing else decides it.
    pub fn accepts(self, from: PortType) -> bool {
        use PortType::{Camera, Data, Deep, Geometry, Image, Mask, Matte};
        match self {
            Image => from == Image,
            Mask => matches!(from, Mask | Matte | Image),
            Matte => matches!(from, Matte | Mask),
            Deep => from == Deep,
            Camera => from == Camera,
            Geometry => from == Geometry,
            Data => from == Data,
        }
    }

    /// The types this input accepts, in words: "a matte or a mask".
    pub fn accepted_in_words(self) -> String {
        let accepted: Vec<&str> =
            PortType::ALL.iter().filter(|t| self.accepts(**t)).map(|t| t.with_article()).collect();
        match accepted.as_slice() {
            [] => "nothing".to_string(),
            [one] => (*one).to_string(),
            [rest @ .., last] => format!("{} or {last}", rest.join(", ")),
        }
    }

    /// The type with its article: "an image", "a matte".
    pub fn with_article(self) -> &'static str {
        match self {
            PortType::Image => "an image",
            PortType::Mask => "a mask",
            PortType::Matte => "a matte",
            PortType::Deep => "deep data",
            PortType::Camera => "a camera",
            PortType::Geometry => "geometry",
            PortType::Data => "data",
        }
    }
}

impl fmt::Display for PortType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for PortType {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        PortType::ALL.into_iter().find(|t| t.as_str() == s).ok_or_else(|| {
            let names: Vec<&str> = PortType::ALL.iter().map(|t| t.as_str()).collect();
            format!("{s:?} is not a port type: the types are {}", names.join(", "))
        })
    }
}

/// An input as a manifest declares it: `in = "image"`, `garbage = "matte?"`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputSpec {
    pub ty: PortType,
    /// Marked with `?`: the node works without it.
    pub optional: bool,
}

impl FromStr for InputSpec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let (ty, optional) = match s.strip_suffix('?') {
            Some(ty) => (ty, true),
            None => (s, false),
        };
        Ok(Self { ty: ty.parse()?, optional })
    }
}

/// An output as a manifest declares it: a type, or `same:<input>` for nodes
/// that pass through whatever they receive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OutputSpec {
    Fixed(PortType),
    /// The type of whatever the named input is connected to, or that input's
    /// own type while it is unconnected.
    Same(String),
}

impl FromStr for OutputSpec {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        match s.strip_prefix("same:") {
            Some(input) if !input.is_empty() => Ok(OutputSpec::Same(input.to_string())),
            Some(_) => Err("`same:` needs the input to take its type from, such as same:in".to_string()),
            None => Ok(OutputSpec::Fixed(s.parse()?)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PortType::{Camera, Data, Deep, Geometry, Image, Mask, Matte};

    /// The data model's table, written out row by row: each input type and
    /// every output type it accepts. Every other pair must be refused.
    const TABLE: [(PortType, &[PortType]); 7] = [
        (Image, &[Image]),
        (Mask, &[Mask, Matte, Image]),
        (Matte, &[Matte, Mask]),
        (Deep, &[Deep]),
        (Camera, &[Camera]),
        (Geometry, &[Geometry]),
        (Data, &[Data]),
    ];

    #[test]
    fn every_pair_follows_the_data_model_table() {
        for (input, allowed) in TABLE {
            for from in PortType::ALL {
                assert_eq!(input.accepts(from), allowed.contains(&from), "{input} from {from}");
            }
        }
    }

    #[test]
    fn accepted_types_read_as_words() {
        assert_eq!(Matte.accepted_in_words(), "a mask or a matte");
        assert_eq!(Mask.accepted_in_words(), "an image, a mask or a matte");
        assert_eq!(Image.accepted_in_words(), "an image");
    }

    #[test]
    fn specs_parse() {
        assert_eq!("matte?".parse::<InputSpec>().unwrap(), InputSpec { ty: Matte, optional: true });
        assert_eq!("image".parse::<InputSpec>().unwrap(), InputSpec { ty: Image, optional: false });
        assert!("picture".parse::<InputSpec>().is_err());
        assert_eq!("same:in".parse::<OutputSpec>().unwrap(), OutputSpec::Same("in".into()));
        assert!("same:".parse::<OutputSpec>().is_err());
    }
}
