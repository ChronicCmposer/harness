use core::cmp::Ordering;

use crate::tables::{GeneralCategory, GENERAL_CATEGORY};

pub fn get_general_category(chr: char) -> GeneralCategory {
    let u = chr as u32;
    match GENERAL_CATEGORY.binary_search_by(|&(start, end, _)| {
        if u < start {
            Ordering::Greater
        } else if u > end {
            Ordering::Less
        } else {
            Ordering::Equal
        }
    }) {
        Ok(index) => GENERAL_CATEGORY[index].2,
        Err(_) => GeneralCategory::Unassigned,
    }
}
