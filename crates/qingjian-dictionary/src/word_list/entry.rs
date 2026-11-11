//! 英文词表中的一条：编码与原样词在共享文字缓冲里的位置，以及词频。

/// 原样词与编码相同时两段指向同一处，不另存。
#[derive(Debug, Clone, Copy)]
pub(super) struct Entry {
    pub(super) code_start: u32,

    pub(super) code_len: u16,

    pub(super) word_start: u32,

    pub(super) word_len: u16,

    pub(super) frequency: u32,
}
