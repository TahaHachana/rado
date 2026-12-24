//! Generated Chrome DevTools Protocol bindings. Do not edit by hand;
//! run `cargo xtask codegen` instead.

/// **Experimental.**
pub mod accessibility;
/// The Browser domain defines methods and events for browser managing.
pub mod browser;
/// Debugger domain exposes JavaScript debugging capabilities. It allows setting and removing
/// breakpoints, stepping through execution, exploring stack traces, etc.
pub mod debugger;
/// This domain exposes DOM read/write operations. Each DOM Node is represented with its mirror object
/// that has an `id`. This `id` can be used to get additional information on the Node, resolve it into
/// the JavaScript object wrapper, etc. It is important that client receives DOM events only for the
/// nodes that are known to the client. Backend keeps track of the nodes that were sent to the client
/// and never sends the same node twice. It is client's responsibility to collect information about
/// the nodes that were sent to the client. Note that `iframe` owner elements will return
/// corresponding document elements as their child nodes.
pub mod dom;
/// DOM debugging allows setting breakpoints on particular DOM operations and events. JavaScript
/// execution will stop on these operations as if there was a regular breakpoint set.
pub mod dom_debugger;
/// This domain emulates different environments for the page.
pub mod emulation;
/// A domain for letting clients substitute browser's network layer with client code.
pub mod fetch;
pub mod input;
/// Input/Output operations for streams produced by DevTools.
pub mod io;
/// Network domain allows tracking network activities of the page. It exposes information about http,
/// file, data and other requests and responses, their headers, bodies, timing, etc.
pub mod network;
/// This domain provides various functionality related to drawing atop the inspected page.
///
/// **Experimental.**
pub mod overlay;
/// Actions and events related to the inspected page belong to the page domain.
pub mod page;
/// Runtime domain exposes JavaScript runtime by means of remote evaluation and mirror objects.
/// Evaluation results are returned as mirror object that expose object type, string representation
/// and unique identifier that can be used for further object reference. Original objects are
/// maintained in memory unless they are either explicitly released or are released along with the
/// other objects in their object group.
pub mod runtime;
pub mod security;
/// **Experimental.**
pub mod storage;
/// Supports additional targets discovery and allows to attach to them.
pub mod target;
