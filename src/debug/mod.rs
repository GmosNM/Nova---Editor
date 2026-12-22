#[cfg(test)]
mod tests;

mod breakpoints;
mod config;
mod manager;
mod protocol;
mod session;

#[cfg(test)]
pub use breakpoints::BreakpointState;
pub use breakpoints::{PathMapping, SourceBreakpoint, same_path};
pub use config::{AdapterDiscovery, DebugRequestKind, LaunchConfiguration};
pub use manager::DebugManager;
pub use session::{
    ConsoleLevel, DebugSession, DebugState, StackFrameInfo, VariableInfo, WatchValue,
};
