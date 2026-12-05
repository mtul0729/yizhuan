//! URL 编码：用标准实现替换各处手写的字节表。
//!
//! `component` 对应浏览器的 `encodeURIComponent` 语义（只保留 RFC 3986
//! unreserved 字符），`uri` 对应 `encodeURI`，`form` 对应
//! `application/x-www-form-urlencoded`（空格编码为 `+`）。

use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

const COMPONENT: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

const URI: &AsciiSet = &NON_ALPHANUMERIC
    .remove(b';')
    .remove(b',')
    .remove(b'/')
    .remove(b'?')
    .remove(b':')
    .remove(b'@')
    .remove(b'&')
    .remove(b'=')
    .remove(b'+')
    .remove(b'$')
    .remove(b'-')
    .remove(b'_')
    .remove(b'.')
    .remove(b'!')
    .remove(b'~')
    .remove(b'*')
    .remove(b'\'')
    .remove(b'(')
    .remove(b')')
    .remove(b'#');

pub(crate) fn component(raw: &str) -> String {
    utf8_percent_encode(raw, COMPONENT).to_string()
}

pub(crate) fn uri(raw: &str) -> String {
    utf8_percent_encode(raw, URI).to_string()
}

pub(crate) fn form(raw: &str) -> String {
    form_urlencoded::byte_serialize(raw.as_bytes()).collect()
}
