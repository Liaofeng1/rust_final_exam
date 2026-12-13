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
use std::borrow::Cow;
use task::{render_parts, ErrorKind, RenderError};
#[test]
fn borrowed_fragments_have_source_identity() {
    let source = String::from("中$原");
    let val = String::from("猫");
    let output = {
        let p = [source.as_str(), "", "$", "$", "${v}"];
        render_parts(&p, |_| Some(&val)).unwrap()
    };
    assert!(matches!(output,Cow::Owned(ref s) if s=="中$原$猫"));
    let root = String::from("x$");
    let p = [&root[1..], "", "$", "${nil}"];
    let o = render_parts(&p, |_| Some("")).unwrap();
    assert!(matches!(o, Cow::Borrowed("$")));
    assert_eq!(o.as_ptr(), root[1..].as_ptr());
    let o = {
        let p = ["$", "{", "v", "}"];
        render_parts(&p, |_| Some(&val)).unwrap()
    };
    assert_eq!(o.as_ptr(), val.as_ptr());
    let same = String::from("hello");
    assert!(matches!(
        render_parts(&[&same[..2], &same[2..]], |_| None),
        Ok(Cow::Owned(_))
    ));
    assert!(matches!(
        render_parts(&["a$x$"], |_| None),
        Ok(Cow::Borrowed("a$x$"))
    ));
}
#[test]
fn names_from_one_piece_borrow_even_at_boundary() {
    let s = "x".repeat(160);
    let p = ["${", &s, "", "", "}"];
    let (res, (n, _)) = allocation::measured(|| {
        render_parts(&p, |name| {
            assert_eq!(name.as_ptr(), s.as_ptr());
            Some("end")
        })
    });
    assert_eq!(n, 0);
    assert!(matches!(res, Ok(Cow::Borrowed("end"))));
}
#[test]
fn zero_allocation_threshold_and_error_precedence() {
    for n in [1, 2, 31, 32, 33, 95] {
        let s = "a".repeat(n);
        let mut p = vec!["${"];
        for i in 0..n {
            p.extend([&s[i..i + 1], ""])
        }
        p.push("}");
        let (res, (alloc, _)) = allocation::measured(|| {
            render_parts(&p, |name| {
                assert_eq!(name, s);
                Some("ok")
            })
        });
        assert!(matches!(res, Ok(Cow::Borrowed("ok"))));
        if n <= 32 {
            assert_eq!(alloc, 0)
        }
    }
    let long = "a".repeat(100);
    let p = ["中", "$", "{", &long, "?", &long, "}"];
    let (r, (n, _)) = allocation::measured(|| render_parts(&p, |_| panic!()));
    assert_eq!(
        r,
        Err(RenderError {
            offset: 3,
            kind: ErrorKind::InvalidName
        })
    );
    assert_eq!(n, 0);
    assert_eq!(
        render_parts(&p[..6], |_| panic!()),
        Err(RenderError {
            offset: 3,
            kind: ErrorKind::Unclosed
        })
    );
}
#[test]
fn lookup_order_and_token_splits() {
    let input = String::from("é$${x}${aa}${aa}$中");
    for i in 0..=input.len() {
        for j in i..=input.len() {
            if !input.is_char_boundary(i) || !input.is_char_boundary(j) {
                continue;
            }
            let parts = [&input[..i], "", &input[i..j], &input[j..]];
            let mut c = 0;
            let out = render_parts(&parts, |s| {
                assert_eq!(s, "aa");
                c += 1;
                Some(if c == 1 { "${later}" } else { "B" })
            })
            .unwrap();
            assert_eq!(out, "é${x}${later}B$中");
            assert_eq!(c, 2);
        }
    }
    let mut c = 0;
    let e = render_parts(&["${a}${", "unknown", "}${z}"], |s| {
        c += 1;
        (s == "a").then_some("")
    })
    .unwrap_err();
    assert_eq!(c, 2);
    assert_eq!(
        e,
        RenderError {
            offset: 4,
            kind: ErrorKind::UnknownName
        }
    );
}
#[test]
fn empty_results_and_empty_slices() {
    let p = vec!["${empty}"; 800];
    let (r, (n, _)) = allocation::measured(|| render_parts(&p, |_| Some("")));
    assert!(matches!(r, Ok(Cow::Borrowed(""))));
    assert_eq!(n, 0);
    assert!(matches!(render_parts(&[], |_| None), Ok(Cow::Borrowed(""))));
}
