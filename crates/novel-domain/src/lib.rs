//! 书稿、资料与审阅规则。只接收内容、版本和时间，不访问设备或网络。
mod documents;
mod manuscript;
mod review;
pub use documents::*;
pub use manuscript::*;
pub use review::*;
