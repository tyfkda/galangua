use array_macro::*;
use std::sync::LazyLock;

use crate::app::consts::*;

pub const X_COUNT: usize = 10;
pub const Y_COUNT: usize = 6;

pub const BASE_Y: i32 = 24;

pub static BASE_X_TABLE: LazyLock<[i32; X_COUNT]> = LazyLock::new(|| {
    let cx = WIDTH / 2;
    let w = 16;

    array![j =>
        cx - ((X_COUNT - 1) as i32) * w / 2 + (j as i32) * w
    ; X_COUNT]
});

pub static BASE_Y_TABLE: LazyLock<[i32; Y_COUNT]> = LazyLock::new(|| {
    let h = 16;

    array![i =>
        BASE_Y + (i as i32) * h
    ; Y_COUNT]
});
