use std::borrow::Cow;

use bevy_ecs::prelude::Entity;
use glam::{Mat4, Vec3};
use vox_journal::{ArrayLayout, ElementKind, JournalArray, JournalFields, JournalValue};

use crate::mob::PathStatus;
use crate::physics::PhysicsRayResult;
use crate::physics_world::RigidBodyKind;

pub(crate) trait ToJournalValue {
    fn journal_value(&self) -> JournalValue;
}

macro_rules! journal_struct {
    ($fields:expr, $prefix:literal, $value:expr, $type:path { $($field:ident),+ $(,)? }) => {{
        let $type { $($field),+ } = $value;
        $(
            $fields.push((
                std::borrow::Cow::Borrowed(concat!($prefix, ".", stringify!($field))),
                crate::debug::journal::fields::ToJournalValue::journal_value($field),
            ));
        )+
    }};
}

pub(crate) use journal_struct;

macro_rules! scalar_values {
    ($($type:ty),+ $(,)?) => {
        $(
            impl ToJournalValue for $type {
                fn journal_value(&self) -> JournalValue {
                    JournalValue::from(*self)
                }
            }
        )+
    };
}

macro_rules! debug_text_values {
    ($($type:ty),+ $(,)?) => {
        $(
            impl ToJournalValue for $type {
                fn journal_value(&self) -> JournalValue {
                    JournalValue::Text(format!("{:?}", self))
                }
            }
        )+
    };
}

macro_rules! array_values {
    ($($type:ty => $element:ident),+ $(,)?) => {
        $(
            impl<const LENGTH: usize> ToJournalValue for [$type; LENGTH] {
                fn journal_value(&self) -> JournalValue {
                    linear_array(ElementKind::$element, 1, bytemuck::cast_slice(self.as_slice()))
                }
            }
        )+
    };
}

scalar_values!(bool, u8, u16, u32, u64, usize, i32, i64, f32, f64);
debug_text_values!(PathStatus, PhysicsRayResult, RigidBodyKind);
array_values!(u8 => U8, u32 => U32, u64 => U64);

impl ToJournalValue for Vec3 {
    fn journal_value(&self) -> JournalValue {
        JournalValue::FloatVector(self.to_array())
    }
}

impl ToJournalValue for [f32; 3] {
    fn journal_value(&self) -> JournalValue {
        JournalValue::FloatVector(*self)
    }
}

impl ToJournalValue for [i32; 3] {
    fn journal_value(&self) -> JournalValue {
        JournalValue::IntegerVector(*self)
    }
}

impl ToJournalValue for [f32; 2] {
    fn journal_value(&self) -> JournalValue {
        linear_array(ElementKind::F32, 1, bytemuck::cast_slice(self.as_slice()))
    }
}

impl ToJournalValue for Mat4 {
    fn journal_value(&self) -> JournalValue {
        linear_array(
            ElementKind::F32,
            4,
            bytemuck::cast_slice(&self.to_cols_array()),
        )
    }
}

impl ToJournalValue for Option<[i32; 3]> {
    fn journal_value(&self) -> JournalValue {
        linear_array(
            ElementKind::I32,
            3,
            bytemuck::cast_slice(self.as_ref().map_or(&[][..], |value| value.as_slice())),
        )
    }
}

impl ToJournalValue for Entity {
    fn journal_value(&self) -> JournalValue {
        JournalValue::Unsigned(self.to_bits())
    }
}

impl ToJournalValue for &str {
    fn journal_value(&self) -> JournalValue {
        JournalValue::Text((*self).to_owned())
    }
}

pub(crate) fn linear_array(element: ElementKind, components: u8, bytes: &[u8]) -> JournalValue {
    JournalValue::Array(JournalArray {
        element,
        components,
        layout: ArrayLayout::Linear,
        bytes: bytes.to_vec(),
    })
}

pub(crate) fn chunk_array(element: ElementKind, components: u8, bytes: &[u8]) -> JournalValue {
    JournalValue::Array(JournalArray {
        element,
        components,
        layout: ArrayLayout::ChunkVoxels,
        bytes: bytes.to_vec(),
    })
}

pub(crate) fn field(
    name: &'static str,
    value: &impl ToJournalValue,
) -> (Cow<'static, str>, JournalValue) {
    (Cow::Borrowed(name), value.journal_value())
}

pub(crate) fn text_fields(entries: impl IntoIterator<Item = (String, String)>) -> JournalFields {
    entries
        .into_iter()
        .map(|(name, value)| (Cow::Owned(name), JournalValue::Text(value)))
        .collect()
}
