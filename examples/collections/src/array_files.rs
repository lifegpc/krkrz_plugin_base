use krkrz_plugin_base::{tp_stub::*, *};
use std::ffi::c_int;

fn for_each_line(slice: &[tjs_char], mut f: impl FnMut(&[tjs_char])) {
    const CR: tjs_char = b'\r' as tjs_char;
    const LF: tjs_char = b'\n' as tjs_char;

    let mut i = 0;
    let mut start = 0;
    while i < slice.len() {
        if slice[i] == CR || slice[i] == LF {
            let line = &slice[start..i];
            let prev = slice[i];
            i += 1;
            if prev == CR && i < slice.len() && slice[i] == LF {
                i += 1;
            }
            f(line);
            start = i;
            continue;
        }
        i += 1;
    }
    if i > start {
        f(&slice[start..i]);
    }
}

pub fn load<C, S: FnMut(&mut C, tjs_uint), T: FnMut(&mut C, tTJSVariant)>(
    name: &str,
    modestr: &str,
    ctx: &mut C,
    mut set_size: S,
    mut push_arr: T,
) {
    let mut stream = create_text_stream_for_read(name, modestr);
    let mut content = ttstr::new();
    stream.read(&mut content, 0);

    let len = content.length() as usize;
    if len == 0 {
        set_size(ctx, 0);
        return;
    }
    let slice = unsafe { std::slice::from_raw_parts(content.c_str(), len) };

    let mut lines: tjs_uint = 0;
    for_each_line(slice, |_| lines += 1);
    set_size(ctx, lines);

    for_each_line(slice, |line| {
        let s = ttstr::from((line.as_ptr(), line.len() as c_int));
        push_arr(ctx, tTJSVariant::from(&s));
    });
}

pub fn save<'a, I: Iterator<Item = &'a tTJSVariant>>(name: &str, modestr: &str, iter: I) {
    let mut stream = create_text_stream_for_write(name, modestr);
    let cr = ttstr::from(tjs_w!("\r\n"));
    #[allow(non_upper_case_globals)]
    for item in iter {
        match item.typ() {
            tTJSVariantType_tvtString | tTJSVariantType_tvtInteger | tTJSVariantType_tvtReal => {
                let s = ttstr::from(item);
                stream.write(&s);
            }
            _ => {}
        }
        stream.write(&cr);
    }
}
