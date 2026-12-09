#![allow(dead_code)]
//! inner doc
use std::fmt;

/// outer doc
#[derive(Debug)]
struct A<'a> {
    s: &'a str, // trailing
}

fn f() -> String {
    let url = "http://example.com/x";
    let raw = r#"a // not a comment "quoted" /* nor this */"#;
    let raw2 = r"C:\path // still string";
    let esc = "quote \" // inside";
    let c = '/';
    let q = '"';
    let bs = '\'';
    let b = b"//bytes";
    /* block
       spanning */
    let n = 1 /* inline */ + 2;
    /* outer /* nested */ still outer */
    format!("{url}{raw}{raw2}{esc}{c}{q}{bs}{:?}#{}", b, n)
}

impl fmt::Display for A<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#[not attr] // {}", self.s)
    }
}
// SPDX-License-Identifier: Apache-2.0
