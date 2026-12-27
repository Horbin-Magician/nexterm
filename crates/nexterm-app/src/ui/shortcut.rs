//! Display text only. Routing stays in the active pane and PTY handlers.
const fn platform(mac: &'static str, other: &'static str) -> &'static str {
    if cfg!(target_os = "macos") {
        mac
    } else {
        other
    }
}

pub const FIND: &str = platform("查找终端  ⌘F", "查找终端  Ctrl+Shift+F");
pub const COPY: &str = platform("⌘C", "Ctrl+Shift+C");
pub const PASTE: &str = platform("⌘V", "Ctrl+Shift+V");
pub const SELECT_ALL: &str = platform("⌘A", "Ctrl+Shift+A");
pub const BOTTOM: &str = "Shift+End";
pub const PASTE_CONFIRM: &str =
    platform("Esc 取消    ⌘ Enter 确认", "Esc 取消    Ctrl + Enter 确认");
pub const EDIT_PATH: &str = platform("编辑路径  ⇧⌘L", "编辑路径  Ctrl+Shift+L");
pub const RECONNECT: &str = platform("重新连接  ⇧⌘R", "重新连接  Ctrl+Shift+R");
pub const CLOSE_TAB: &str = platform("关闭标签  ⌘W", "关闭标签  Ctrl+Shift+W");
pub const NEW_TAB: &str = platform("新标签  ⌘T", "新标签  Ctrl+Shift+T");
pub const QUEUE: &str = platform("传输队列  ⇧⌘J", "传输队列  Ctrl+Shift+J");
pub const POSITION: &str = platform("⌘", "Ctrl+");
pub const PROFILES: &str = platform("⌘F 搜索      ⌘S 保存", "Ctrl+F 搜索      Ctrl+S 保存");
pub const TERMINAL_COMPACT: &str = platform("⌘C / ⌘V", "Ctrl+Shift+C / V");
pub const TERMINAL: &str = platform(
    "⌘C 复制    ⌘V 粘贴    ⇧⌘R 重连",
    "Ctrl+Shift+C 复制    Ctrl+Shift+V 粘贴    Ctrl+Shift+R 重连",
);
