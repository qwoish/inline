//! Runs the tests of the undo every text field has. It's in the vendored gpui-component, whose
//! own tests can't run from here.

#[allow(dead_code)]
#[allow(clippy::bool_assert_comparison)] // as upstream wrote it
#[path = "../../../vendor/gpui-component/src/history.rs"]
mod history;
