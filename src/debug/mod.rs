#[cfg(test)]
mod tests;

mod breakpoints;
mod config;
mod manager;
mod protocol;
mod session;

pub use breakpoints::{
    BreakpointState, FunctionBreakpoint, PathMapping, SourceBreakpoint, map_local_path, normalized_key,
    same_path,
};
pub use config::{
    AdapterDiscovery, DebugRequestKind, LaunchConfiguration, adapter_for_file, adapter_label_for_id,
    builtin_launch_configurations, discover_adapter,
};
pub use manager::DebugManager;
pub use protocol::{DapClient, DapIncoming, encode_message, read_message, write_message};
pub use session::{
    BreakpointUpdate, ConsoleEntry, ConsoleLevel, DebugCapabilities, DebugSession, DebugState,
    HoverInfo, ScopeInfo, StackFrameInfo, ThreadInfo, VariableInfo, WatchValue,
};
