#[cfg_attr(target_os = "linux", allow(dead_code))]
#[derive(Clone, Debug, PartialEq)]
pub enum Listed<T> {
    Item(String, T),
    Under(String, Vec<Listed<T>>),
    Line,
}
