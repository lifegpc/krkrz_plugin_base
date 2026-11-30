//! Small `TjsParam` helpers the base crate does not provide.

use krkrz_plugin_base::param::TypeError;
use krkrz_plugin_base::{TjsParam, tp_stub::*};

/// A `bool` argument or property value.
///
/// `krkrz_plugin_base` implements [`TjsParam`] for numbers and strings only, because TJS
/// has no boolean type. This mirrors the original plugin, which converts the argument with
/// `tTJSVariant::operator bool()`: any non-zero number is true.
pub struct TjsBool(pub bool);

impl<'a> TjsParam<'a> for TjsBool {
    type Error = TypeError;
    fn to_param(param: &'a mut tTJSVariant) -> Result<Self, Self::Error> {
        if param.can_as_integer() {
            Ok(Self(param.as_integer() != 0))
        } else if param.can_as_real() {
            Ok(Self(param.as_real() != 0.0))
        } else {
            Err(TypeError("bool"))
        }
    }
}

/// A TJS object argument.
///
/// Keeps the raw `iTJSDispatch2` pointer *without* adding a reference, matching the
/// original's `tTJSVariant::AsObjectNoAddRef()`. The object passed to
/// `Window.TouchMouse` is the `Window` that owns the helper, so holding a strong
/// reference here would keep the window alive forever.
pub struct TjsObjectRef(pub *mut iTJSDispatch2);

impl<'a> TjsParam<'a> for TjsObjectRef {
    type Error = TypeError;
    fn to_param(param: &'a mut tTJSVariant) -> Result<Self, Self::Error> {
        if param.is_object() {
            Ok(Self(param.as_object_no_add_ref()))
        } else {
            Err(TypeError("object"))
        }
    }
}
