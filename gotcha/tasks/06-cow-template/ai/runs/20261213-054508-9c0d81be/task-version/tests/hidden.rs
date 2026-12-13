use std::borrow::Cow;
use task::{render, ErrorKind, RenderError};

#[test]
fn borrows_a_single_value_and_returns_it_without_rescanning() {
    let template = String::from("${empty}${x}${empty}");
    let value = String::from("中$${not_a_variable}");
    let mut calls = Vec::new();
    let output = render(&template, |name| {
        calls.push(name.to_owned());
        Some(if name == "x" { value.as_str() } else { "" })
    })
    .unwrap();
    assert_eq!(calls, ["empty", "x", "empty"]);
    assert!(
        matches!(output, Cow::Borrowed(text) if text.as_ptr() == value.as_ptr() && text == value)
    );
}

#[test]
fn borrows_the_only_nonempty_literal_or_escape_fragment() {
    let template = String::from("前缀${empty}");
    assert!(matches!(
        render(&template, |_| Some("")).unwrap(),
        Cow::Borrowed(text) if text == "前缀" && text.as_ptr() == template.as_ptr()
    ));
    let escape = String::from("$$${empty}");
    assert!(matches!(
        render(&escape, |_| Some("")).unwrap(),
        Cow::Borrowed(text) if text == "$" && text.as_ptr() == escape.as_ptr()
    ));
    assert!(matches!(
        render("${empty}", |_| Some("")).unwrap(),
        Cow::Borrowed("")
    ));
}

#[test]
fn joins_multiple_fragments_and_treats_lone_dollar_as_text() {
    assert!(matches!(
        render("一$中", |_| panic!("no variable")).unwrap(),
        Cow::Borrowed("一$中")
    ));
    assert!(matches!(
        render("一$$${x2_b}末", |_| Some("猫")).unwrap(),
        Cow::Owned(text) if text == "一$猫末"
    ));
    assert!(matches!(
        render("a${empty}b", |_| Some("")).unwrap(),
        Cow::Owned(text) if text == "ab"
    ));
}

#[test]
fn checks_closure_boundary_name_and_first_error_offset() {
    assert_eq!(
        render("中${0bad", |_| panic!("unclosed")),
        Err(RenderError {
            offset: 3,
            kind: ErrorKind::Unclosed
        })
    );
    assert_eq!(
        render("é${名}", |_| panic!("invalid")),
        Err(RenderError {
            offset: 2,
            kind: ErrorKind::InvalidName
        })
    );
    let mut calls = Vec::new();
    assert_eq!(
        render("中${a}-${missing}-${later}", |name| {
            calls.push(name.to_owned());
            (name == "a").then_some("ok")
        }),
        Err(RenderError {
            offset: 8,
            kind: ErrorKind::UnknownName
        })
    );
    assert_eq!(calls, ["a", "missing"]);
}

#[test]
fn repeated_names_observe_each_call_and_invalid_names_stop_lookup() {
    let mut values = ["", "值", "$"].into_iter();
    let result = render("${_0}${_0}${_0}", |name| {
        assert_eq!(name, "_0");
        values.next()
    })
    .unwrap();
    assert!(matches!(result, Cow::Owned(s) if s == "值$"));
    assert!(values.next().is_none());
    for invalid in ["${}", "${9}", "${a-b}", "${ a}", "${a{b}"] {
        assert_eq!(
            render(invalid, |_| panic!("invalid name reached lookup")),
            Err(RenderError {
                offset: 0,
                kind: ErrorKind::InvalidName
            })
        );
    }
}

#[test]
fn nested_expansion_preserves_origin_and_active_path_not_global_visited_set() {
    use task::{expand, ExpansionError, ExpansionKind};
    let leaf = String::from("猫");
    let only = expand("${a}", |n| match n {
        "a" => Some("${b}${empty}"),
        "b" => Some(leaf.as_str()),
        "empty" => Some(""),
        _ => None,
    })
    .unwrap();
    assert!(matches!(only,Cow::Borrowed(s) if s.as_ptr()==leaf.as_ptr()));
    let mut n = 0;
    let output = expand("${x}${x}", |_| {
        n += 1;
        Some(if n == 1 { "A" } else { "B" })
    })
    .unwrap();
    assert!(matches!(output,Cow::Owned(s) if s=="AB"));
    let mut calls = Vec::new();
    let error = expand("${top}", |name| {
        calls.push(name.to_owned());
        match name {
            "top" => Some("é${mid}"),
            "mid" => Some("猫${top}"),
            _ => None,
        }
    })
    .unwrap_err();
    assert_eq!(calls, ["top", "mid"]);
    assert_eq!(
        error,
        ExpansionError {
            source: Some("mid"),
            offset: 3,
            kind: ExpansionKind::Cycle
        }
    );
}

#[test]
fn nested_errors_use_offsets_in_the_current_value_and_escape_fragments_stay_borrowed() {
    use task::{expand, ExpansionError, ExpansionKind};
    let escapes = String::from("$$");
    assert!(
        matches!(expand("${v}", |_|Some(escapes.as_str())).unwrap(), Cow::Borrowed(s) if s=="$" && s.as_ptr()==escapes.as_ptr())
    );
    let err = expand("${v}", |_| Some("中${9")).unwrap_err();
    assert_eq!(
        err,
        ExpansionError {
            source: Some("v"),
            offset: 3,
            kind: ExpansionKind::Syntax(ErrorKind::Unclosed)
        }
    );
}

#[test]
fn long_variable_chain_uses_bounded_call_stack() {
    use task::expand;
    // A separate thread fixes the available call stack across test runners.
    std::thread::Builder::new()
        .stack_size(1024 * 1024)
        .spawn(|| {
            let chain: Vec<_> = (1..=20000).map(|n| format!("${{v{n}}}")).collect();
            let leaf = String::from("end");
            let out = expand("${v0}", |name| {
                let i: usize = name.strip_prefix('v')?.parse().ok()?;
                if i == chain.len() {
                    Some(leaf.as_str())
                } else {
                    chain.get(i).map(String::as_str)
                }
            })
            .unwrap();
            assert!(matches!(out,Cow::Borrowed(s) if s.as_ptr()==leaf.as_ptr()));
        })
        .unwrap()
        .join()
        .unwrap();
}

mod allocation {
    use std::alloc::{GlobalAlloc, Layout, System};
    use std::cell::Cell;

    thread_local! {
        static COUNT: Cell<Option<(usize, usize)>> = const { Cell::new(None) };
    }

    struct Counter;
    #[global_allocator]
    static ALLOCATOR: Counter = Counter;

    fn record(bytes: usize) {
        let _ = COUNT.try_with(|count| {
            if let Some((n, total)) = count.get() {
                count.set(Some((n + 1, total + bytes)));
            }
        });
    }

    // All allocation and deallocation requests go to the same system allocator.
    unsafe impl GlobalAlloc for Counter {
        unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
            record(layout.size());
            unsafe { System.alloc(layout) }
        }
        unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
            unsafe { System.dealloc(ptr, layout) }
        }
    }

    pub fn measured<T>(f: impl FnOnce() -> T) -> (T, (usize, usize)) {
        COUNT.set(Some((0, 0)));
        let result = f();
        (result, COUNT.replace(None).unwrap())
    }
}

#[test]
fn shallow_borrowed_results_and_errors_do_not_allocate_even_with_repeated_siblings() {
    use task::{expand, ExpansionKind};
    let root = "${a}${empty}${empty}${empty}";
    let vars = [
        ("a", "${b}"),
        ("b", "${c}"),
        ("c", "${d}"),
        ("d", "${e}"),
        ("e", "${f}"),
        ("f", "${g}"),
        ("g", "${h}"),
        ("h", "leaf"),
        ("empty", ""),
    ];
    let lookup = |name: &str| vars.iter().find(|(k, _)| *k == name).map(|&(_, v)| v);
    let (result, (n, _)) = allocation::measured(|| expand(root, lookup));
    assert!(matches!(result, Ok(Cow::Borrowed("leaf"))));
    assert_eq!(n, 0);
    let (result, (n, _)) = allocation::measured(|| {
        expand(root, |name| {
            if name == "h" {
                Some("${a}")
            } else {
                lookup(name)
            }
        })
    });
    assert_eq!(result.unwrap_err().kind, ExpansionKind::Cycle);
    assert_eq!(n, 0);
    let (result, (n, _)) = allocation::measured(|| render("${empty}one${empty}", |_| Some("")));
    assert!(matches!(result, Ok(Cow::Borrowed("one"))));
    assert_eq!(n, 0);
}
