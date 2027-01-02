use std::collections::{HashMap, HashSet};

use rspirv_reflect::rspirv::dr::{Module, Operand};
use rspirv_reflect::spirv::{Capability, Decoration, ExecutionModel, Op, StorageClass};
use rspirv_reflect::{DescriptorType, Reflection};
use thiserror::Error;

const SPIRV_HEADER_WORDS: usize = 5;
const OP_EXT_INST: u16 = 12;
const OP_FUNCTION: u16 = 54;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReflectedBinding {
    pub set: u32,
    pub binding: u32,
    pub descriptor_type: DescriptorType,
}

#[derive(Clone, Debug, Default)]
pub struct SpirvReflectionSummary {
    pub bindings: Vec<ReflectedBinding>,
    pub push_constant_size: u32,
    pub entry_point_names: Vec<String>,
    pub requires_mesh_shader: bool,
    pub writable_vertex_buffers: Vec<String>,
}

#[derive(Debug, Error)]
pub enum ReflectionError {
    #[error("Falha na reflexao SPIR-V: {0}")]
    Reflect(String),
}

pub fn reflect_spirv(spirv_bytes: &[u8]) -> Result<SpirvReflectionSummary, ReflectionError> {
    let sanitized = strip_module_level_ext_inst(spirv_bytes);
    let reflection = Reflection::new_from_spirv(&sanitized)
        .map_err(|err| ReflectionError::Reflect(format!("{err:?}")))?;

    let descriptor_sets = reflection
        .get_descriptor_sets()
        .map_err(|err| ReflectionError::Reflect(format!("{err:?}")))?;

    let mut bindings = Vec::new();
    for (set_index, set_bindings) in descriptor_sets {
        for (binding_index, info) in set_bindings {
            bindings.push(ReflectedBinding {
                set: set_index,
                binding: binding_index,
                descriptor_type: info.ty,
            });
        }
    }
    bindings.sort_by_key(|entry| (entry.set, entry.binding));

    let push_constant_size = reflection
        .get_push_constant_range()
        .map_err(|err| ReflectionError::Reflect(format!("{err:?}")))?
        .map(|range| range.size)
        .unwrap_or(0);

    let entry_point_names = reflection
        .0
        .entry_points
        .iter()
        .flat_map(|instruction| &instruction.operands)
        .filter_map(|operand| match operand {
            Operand::LiteralString(name) => Some(name.clone()),
            _ => None,
        })
        .collect();

    let requires_mesh_shader = reflection
        .0
        .capabilities
        .iter()
        .flat_map(|instruction| &instruction.operands)
        .any(|operand| matches!(operand, Operand::Capability(Capability::MeshShadingEXT)));

    Ok(SpirvReflectionSummary {
        bindings,
        push_constant_size,
        entry_point_names,
        requires_mesh_shader,
        writable_vertex_buffers: writable_vertex_buffers(&reflection.0),
    })
}

fn writable_vertex_buffers(module: &Module) -> Vec<String> {
    let storage_buffers: HashSet<u32> = module
        .types_global_values
        .iter()
        .filter(|instruction| {
            matches!(
                instruction.operands.first(),
                Some(Operand::StorageClass(StorageClass::StorageBuffer))
            ) && instruction.class.opcode == Op::Variable
        })
        .filter_map(|instruction| instruction.result_id)
        .collect();
    let read_only: HashSet<u32> = module
        .annotations
        .iter()
        .filter_map(|instruction| match instruction.operands.as_slice() {
            [
                Operand::IdRef(target),
                Operand::Decoration(Decoration::NonWritable),
            ] => Some(*target),
            _ => None,
        })
        .collect();
    let names: HashMap<u32, &str> = module
        .debug_names
        .iter()
        .filter_map(|instruction| match instruction.operands.as_slice() {
            [Operand::IdRef(target), Operand::LiteralString(name)] => {
                Some((*target, name.as_str()))
            }
            _ => None,
        })
        .collect();
    module
        .entry_points
        .iter()
        .filter(|instruction| {
            matches!(
                instruction.operands.first(),
                Some(Operand::ExecutionModel(ExecutionModel::Vertex))
            )
        })
        .flat_map(|instruction| &instruction.operands)
        .filter_map(|operand| match operand {
            Operand::IdRef(variable) => Some(variable),
            _ => None,
        })
        .filter(|variable| storage_buffers.contains(variable) && !read_only.contains(variable))
        .map(|variable| names.get(variable).copied().unwrap_or_default().to_string())
        .collect()
}

fn strip_module_level_ext_inst(spirv_bytes: &[u8]) -> Vec<u8> {
    if spirv_bytes.len() < SPIRV_HEADER_WORDS * 4 || !spirv_bytes.len().is_multiple_of(4) {
        return spirv_bytes.to_vec();
    }
    let words: Vec<u32> = spirv_bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|chunk| u32::from_le_bytes(*chunk))
        .collect();
    let mut output_words: Vec<u32> = Vec::with_capacity(words.len());
    output_words.extend_from_slice(&words[..SPIRV_HEADER_WORDS]);

    let mut cursor = SPIRV_HEADER_WORDS;
    let mut in_functions = false;
    while cursor < words.len() {
        let header = words[cursor];
        let word_count = (header >> 16) as usize;
        let opcode = (header & 0xFFFF) as u16;
        if word_count == 0 || cursor + word_count > words.len() {
            return spirv_bytes.to_vec();
        }
        if opcode == OP_FUNCTION {
            in_functions = true;
        }
        if !in_functions && opcode == OP_EXT_INST {
            cursor += word_count;
            continue;
        }
        output_words.extend_from_slice(&words[cursor..cursor + word_count]);
        cursor += word_count;
    }

    let mut output_bytes = Vec::with_capacity(output_words.len() * 4);
    for word in output_words {
        output_bytes.extend_from_slice(&word.to_le_bytes());
    }
    output_bytes
}
