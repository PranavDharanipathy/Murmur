//! File patterns.

/// `*` matches within a folder, `**` across folders.
pub fn matches(pattern: &str, path: &str) -> bool {
    bytes(pattern.as_bytes(), path.as_bytes())
}

fn bytes(pattern: &[u8], path: &[u8]) -> bool {
    match pattern {
        [] => path.is_empty(),
        [b'*', b'*', b'/', rest @ ..] => {
            bytes(rest, path)
                || (0..path.len()).any(|i| path[i] == b'/' && bytes(rest, &path[i + 1..]))
        }
        [b'*', b'*'] => true,
        [b'*', rest @ ..] => (0..=path.len())
            .take_while(|&i| i == 0 || path[i - 1] != b'/')
            .any(|i| bytes(rest, &path[i..])),
        [c, rest @ ..] => path.first() == Some(c) && bytes(rest, &path[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::matches as m;

    #[test]
    fn patterns() {
        assert!(m("a/*.py", "a/b.py") && !m("a/*.py", "a/c/b.py") && !m("a/*.py", "a/b.pyc"));
        assert!(m("**/*.py", "b.py") && m("**/*.py", "a/c/b.py") && m("a/**", "a/c/b.py"));
        assert!(m("a/**/x", "a/x") && m("a/**/x", "a/b/c/x") && !m("a/**/x", "a/bx"));
        assert!(m("test_*.py", "test_.py") && !m("", "a") && m("", ""));
    }
}
