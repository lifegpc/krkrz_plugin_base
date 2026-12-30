//! Owned argument lists for TJS dispatch calls.
//!
//! TJS APIs accept a contiguous `tTJSVariant **`, but the variants behind
//! those pointers must remain alive for the duration of the call.  These
//! types keep that ownership together with the pointer list.

use crate::tp_stub::tTJSVariant;
use std::ops::{Deref, DerefMut};

/// Shared interface for owned TJS call argument lists.
///
/// This trait is dyn-compatible, so callers can erase different argument list
/// types behind `&mut dyn Tjs2Args` or `Box<dyn Tjs2Args>`, or accept any of
/// them via `impl Tjs2Args`.
pub trait Tjs2Args {
    /// Returns the number of arguments.
    fn len(&self) -> usize;

    /// Returns whether this argument list is empty.
    #[inline]
    fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Returns the argument pointer list as a slice.
    fn as_slice(&self) -> &[*mut tTJSVariant];

    /// Returns the argument pointer list as a mutable slice.
    fn as_mut_slice(&mut self) -> &mut [*mut tTJSVariant];

    /// Returns a pointer to the argument pointer list for TJS dispatch calls.
    #[inline]
    fn as_ptr(&self) -> *const *mut tTJSVariant {
        self.as_slice().as_ptr()
    }

    /// Returns a mutable pointer to the argument pointer list for TJS dispatch calls.
    #[inline]
    fn as_mut_ptr(&mut self) -> *mut *mut tTJSVariant {
        self.as_mut_slice().as_mut_ptr()
    }
}

/// An owned, fixed-size list of TJS call arguments.
///
/// The variants are boxed so moving this wrapper cannot invalidate the
/// pointers exposed through [`DerefMut`].
pub struct Tjs2ArgsArray<const N: usize> {
    values: Box<[tTJSVariant; N]>,
    params: [*mut tTJSVariant; N],
}

impl<const N: usize> Tjs2ArgsArray<N> {
    /// Creates an argument list from owned variants.
    pub fn new(values: [tTJSVariant; N]) -> Self {
        let mut values = Box::new(values);
        let params = std::array::from_fn(|index| &mut values[index] as *mut tTJSVariant);
        Self { values, params }
    }
}

impl<const N: usize> Tjs2Args for Tjs2ArgsArray<N> {
    #[inline]
    fn len(&self) -> usize {
        self.values.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    #[inline]
    fn as_slice(&self) -> &[*mut tTJSVariant] {
        &self.params
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [*mut tTJSVariant] {
        &mut self.params
    }
}

impl<const N: usize> Deref for Tjs2ArgsArray<N> {
    type Target = [*mut tTJSVariant; N];

    fn deref(&self) -> &Self::Target {
        &self.params
    }
}

impl<const N: usize> DerefMut for Tjs2ArgsArray<N> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.params
    }
}

/// An owned, dynamically sized list of TJS call arguments.
pub struct Tjs2ArgsVec {
    values: Vec<tTJSVariant>,
    params: Vec<*mut tTJSVariant>,
}

impl Tjs2ArgsVec {
    /// Creates an argument list from owned variants.
    pub fn new(mut values: Vec<tTJSVariant>) -> Self {
        let params = values
            .iter_mut()
            .map(|value| value as *mut tTJSVariant)
            .collect();
        Self { values, params }
    }
}

impl Tjs2Args for Tjs2ArgsVec {
    #[inline]
    fn len(&self) -> usize {
        self.values.len()
    }

    #[inline]
    fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    #[inline]
    fn as_slice(&self) -> &[*mut tTJSVariant] {
        &self.params
    }

    #[inline]
    fn as_mut_slice(&mut self) -> &mut [*mut tTJSVariant] {
        &mut self.params
    }
}

impl Deref for Tjs2ArgsVec {
    type Target = [*mut tTJSVariant];

    fn deref(&self) -> &Self::Target {
        &self.params
    }
}

impl DerefMut for Tjs2ArgsVec {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.params
    }
}
