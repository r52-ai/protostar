// SPDX-License-Identifier: MIT OR Apache-2.0
//! Errors, with the codes of the command API (command-api.md, Errors).

use std::fmt;

/// The error codes the model can give. They are the command API's codes, so
/// the command layer passes them on unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ErrorCode {
    UnknownNode,
    UnknownParam,
    UnknownType,
    PortTypeMismatch,
    Cycle,
    InvalidValue,
    NameTaken,
    NotAnimatable,
    UnknownId,
    IoError,
    /// An expression that does not parse. The error's path ends with the
    /// character, counted from 1.
    ExprParse,
    StaleRev,
    ChangesetConflict,
    NoTransaction,
    /// A node can't render: an input it needs, a file it reads or a setting
    /// it can't use. The message names the node.
    RenderError,
    /// The artist refused an MCP client's call (M5, with MCP).
    NotAllowed,
}

impl ErrorCode {
    /// The code as the API writes it, such as `port_type_mismatch`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::UnknownNode => "unknown_node",
            ErrorCode::UnknownParam => "unknown_param",
            ErrorCode::UnknownType => "unknown_type",
            ErrorCode::PortTypeMismatch => "port_type_mismatch",
            ErrorCode::Cycle => "cycle",
            ErrorCode::InvalidValue => "invalid_value",
            ErrorCode::NameTaken => "name_taken",
            ErrorCode::NotAnimatable => "not_animatable",
            ErrorCode::UnknownId => "unknown_id",
            ErrorCode::IoError => "io_error",
            ErrorCode::ExprParse => "expr_parse",
            ErrorCode::StaleRev => "stale_rev",
            ErrorCode::ChangesetConflict => "changeset_conflict",
            ErrorCode::NoTransaction => "no_transaction",
            ErrorCode::RenderError => "render_error",
            ErrorCode::NotAllowed => "not_allowed",
        }
    }
}

impl ErrorCode {
    /// Every code, in the order of the command API's table.
    pub const ALL: [ErrorCode; 16] = [
        ErrorCode::UnknownNode,
        ErrorCode::UnknownParam,
        ErrorCode::UnknownType,
        ErrorCode::PortTypeMismatch,
        ErrorCode::Cycle,
        ErrorCode::InvalidValue,
        ErrorCode::ExprParse,
        ErrorCode::NameTaken,
        ErrorCode::StaleRev,
        ErrorCode::ChangesetConflict,
        ErrorCode::NotAnimatable,
        ErrorCode::UnknownId,
        ErrorCode::NoTransaction,
        ErrorCode::IoError,
        ErrorCode::RenderError,
        ErrorCode::NotAllowed,
    ];
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Something the model refused, or a file it could not read or write.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelError {
    pub code: ErrorCode,
    /// A sentence for people, naming what was refused and why.
    pub message: String,
    /// A JSON pointer into the comp file at the thing refused, such as
    /// `/graph/nodes/n_0b11e4/inputs/mask`.
    pub path: Option<String>,
    /// What to do instead, when there is something useful to say.
    pub hint: Option<String>,
}

impl ModelError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into(), path: None, hint: None }
    }

    pub fn at(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    pub fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

impl fmt::Display for ModelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)?;
        if let Some(path) = &self.path {
            write!(f, " (at {path})")?;
        }
        Ok(())
    }
}

impl std::error::Error for ModelError {}

pub type Result<T, E = ModelError> = std::result::Result<T, E>;

pub(crate) fn err(code: ErrorCode, message: impl Into<String>) -> ModelError {
    ModelError::new(code, message)
}
