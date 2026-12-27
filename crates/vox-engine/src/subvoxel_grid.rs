use std::mem::{align_of, size_of};

use bytemuck::{Pod, Zeroable};

pub const SUBVOXEL_GRID_DIMENSION: usize = 16;
pub const SUBVOXEL_CELL_COUNT: usize =
    SUBVOXEL_GRID_DIMENSION * SUBVOXEL_GRID_DIMENSION * SUBVOXEL_GRID_DIMENSION;
pub const SUBVOXEL_OCCUPANCY_WORDS: usize = SUBVOXEL_CELL_COUNT / 32;
pub const SUBVOXEL_ALPHA_WORDS: usize = SUBVOXEL_CELL_COUNT / 8;
pub const SUBVOXEL_COARSE_DIMENSION: usize = 4;
pub const SUBVOXEL_COARSE_WORDS: usize = 2;
pub const SUBVOXEL_ALPHA_OPAQUE: u8 = 15;
pub const SUBVOXEL_HEADER_FLAG_HAS_OPAQUE: u32 = 1 << 24;
pub const SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT: u32 = 1 << 25;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct SubvoxelGridHeader {
    pub coarse_mask: [u32; SUBVOXEL_COARSE_WORDS],
    // bits 0..3 = min_x | bits 4..7 = min_y | bits 8..11 = min_z | bits 12..15 = max_x | bits 16..19 = max_y | bits 20..23 = max_z | bit 24 = has_opaque | bit 25 = has_translucent
    pub packed_bounds_and_flags: u32,
    pub occupied_count: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct SubvoxelSlotGpu {
    pub header: SubvoxelGridHeader,
    pub occupancy: [u32; SUBVOXEL_OCCUPANCY_WORDS],
    pub color_rgb565: [u16; SUBVOXEL_CELL_COUNT],
    pub alpha4: [u32; SUBVOXEL_ALPHA_WORDS],
}

const _: () = assert!(size_of::<SubvoxelGridHeader>() == 16);
const _: () = assert!(align_of::<SubvoxelGridHeader>() == 4);
const _: () = assert!(size_of::<SubvoxelSlotGpu>() == 10_768);
const _: () = assert!(align_of::<SubvoxelSlotGpu>() == 4);

impl Default for SubvoxelSlotGpu {
    fn default() -> Self {
        Self::zeroed()
    }
}

impl SubvoxelSlotGpu {
    pub fn new_boxed() -> Box<Self> {
        bytemuck::allocation::zeroed_box()
    }

    pub fn clear(&mut self) {
        self.header = SubvoxelGridHeader::default();
        self.occupancy.fill(0);
        self.color_rgb565.fill(0);
        self.alpha4.fill(0);
    }

    pub fn set_voxel(&mut self, x: u32, y: u32, z: u32, rgb565: u16, alpha4: u8) {
        if x >= SUBVOXEL_GRID_DIMENSION as u32
            || y >= SUBVOXEL_GRID_DIMENSION as u32
            || z >= SUBVOXEL_GRID_DIMENSION as u32
        {
            return;
        }
        if alpha4 == 0 {
            self.clear_voxel(x, y, z);
            return;
        }
        let linear_index = subvoxel_linear_index(x, y, z);
        self.occupancy[linear_index >> 5] |= 1u32 << (linear_index & 31);
        self.color_rgb565[linear_index] = rgb565;
        let nibble_shift = (linear_index & 7) * 4;
        let clamped_alpha = (alpha4.min(SUBVOXEL_ALPHA_OPAQUE)) as u32;
        let word = &mut self.alpha4[linear_index >> 3];
        *word = (*word & !(0xFu32 << nibble_shift)) | (clamped_alpha << nibble_shift);
    }

    pub fn clear_voxel(&mut self, x: u32, y: u32, z: u32) {
        if x >= SUBVOXEL_GRID_DIMENSION as u32
            || y >= SUBVOXEL_GRID_DIMENSION as u32
            || z >= SUBVOXEL_GRID_DIMENSION as u32
        {
            return;
        }
        let linear_index = subvoxel_linear_index(x, y, z);
        self.occupancy[linear_index >> 5] &= !(1u32 << (linear_index & 31));
        self.color_rgb565[linear_index] = 0;
        let nibble_shift = (linear_index & 7) * 4;
        self.alpha4[linear_index >> 3] &= !(0xFu32 << nibble_shift);
    }

    pub fn is_occupied(&self, x: u32, y: u32, z: u32) -> bool {
        if x >= SUBVOXEL_GRID_DIMENSION as u32
            || y >= SUBVOXEL_GRID_DIMENSION as u32
            || z >= SUBVOXEL_GRID_DIMENSION as u32
        {
            return false;
        }
        let linear_index = subvoxel_linear_index(x, y, z);
        ((self.occupancy[linear_index >> 5] >> (linear_index & 31)) & 1) != 0
    }

    pub fn read_color_rgb565(&self, x: u32, y: u32, z: u32) -> u16 {
        if x >= SUBVOXEL_GRID_DIMENSION as u32
            || y >= SUBVOXEL_GRID_DIMENSION as u32
            || z >= SUBVOXEL_GRID_DIMENSION as u32
        {
            return 0;
        }
        self.color_rgb565[subvoxel_linear_index(x, y, z)]
    }

    pub fn read_alpha4(&self, x: u32, y: u32, z: u32) -> u8 {
        if x >= SUBVOXEL_GRID_DIMENSION as u32
            || y >= SUBVOXEL_GRID_DIMENSION as u32
            || z >= SUBVOXEL_GRID_DIMENSION as u32
        {
            return 0;
        }
        let linear_index = subvoxel_linear_index(x, y, z);
        let nibble_shift = (linear_index & 7) * 4;
        ((self.alpha4[linear_index >> 3] >> nibble_shift) & 0xF) as u8
    }

    pub fn rebuild_header(&mut self) {
        let mut coarse_mask = [0u32; SUBVOXEL_COARSE_WORDS];
        let mut occupied_count = 0u32;
        let mut min_x = u32::MAX;
        let mut min_y = u32::MAX;
        let mut min_z = u32::MAX;
        let mut max_x = 0u32;
        let mut max_y = 0u32;
        let mut max_z = 0u32;
        let mut flags = 0u32;

        for word_index in 0..SUBVOXEL_OCCUPANCY_WORDS {
            let mut word = self.occupancy[word_index];
            while word != 0 {
                let bit = word.trailing_zeros();
                word &= word - 1;
                let linear_index = (word_index * 32) + (bit as usize);
                let x = (linear_index & 15) as u32;
                let z = ((linear_index >> 4) & 15) as u32;
                let y = ((linear_index >> 8) & 15) as u32;

                let coarse_index = subvoxel_coarse_index(x, y, z);
                coarse_mask[coarse_index >> 5] |= 1u32 << (coarse_index & 31);
                occupied_count += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                min_z = min_z.min(z);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                max_z = max_z.max(z);

                let nibble_shift = (linear_index & 7) * 4;
                let alpha = ((self.alpha4[linear_index >> 3] >> nibble_shift) & 0xF) as u8;
                if alpha == SUBVOXEL_ALPHA_OPAQUE {
                    flags |= SUBVOXEL_HEADER_FLAG_HAS_OPAQUE;
                } else if alpha > 0 {
                    flags |= SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT;
                }
            }
        }

        if occupied_count == 0 {
            self.header = SubvoxelGridHeader::default();
            return;
        }

        let packed_bounds_and_flags = min_x
            | (min_y << 4)
            | (min_z << 8)
            | (max_x << 12)
            | (max_y << 16)
            | (max_z << 20)
            | flags;
        self.header = SubvoxelGridHeader {
            coarse_mask,
            packed_bounds_and_flags,
            occupied_count,
        };
    }

    pub fn unpacked_bounds(&self) -> Option<([u32; 3], [u32; 3])> {
        if self.header.occupied_count == 0 {
            return None;
        }
        let packed = self.header.packed_bounds_and_flags;
        let min_corner = [packed & 0xF, (packed >> 4) & 0xF, (packed >> 8) & 0xF];
        let max_corner = [
            (packed >> 12) & 0xF,
            (packed >> 16) & 0xF,
            (packed >> 20) & 0xF,
        ];
        Some((min_corner, max_corner))
    }
}

pub fn subvoxel_linear_index(x: u32, y: u32, z: u32) -> usize {
    (x as usize) | ((z as usize) << 4) | ((y as usize) << 8)
}

pub fn subvoxel_coarse_index(x: u32, y: u32, z: u32) -> usize {
    ((x >> 2) as usize) | (((z >> 2) as usize) << 2) | (((y >> 2) as usize) << 4)
}

pub fn pack_rgb565_srgb(red: u8, green: u8, blue: u8) -> u16 {
    (((red as u16) >> 3) << 11) | (((green as u16) >> 2) << 5) | ((blue as u16) >> 3)
}

pub fn unpack_rgb565_srgb(packed: u16) -> [f32; 3] {
    let red = ((packed >> 11) & 0x1F) as f32 / 31.0;
    let green = ((packed >> 5) & 0x3F) as f32 / 63.0;
    let blue = (packed & 0x1F) as f32 / 31.0;
    [red, green, blue]
}

pub fn unpack_rgb565_linear(packed: u16) -> [f32; 3] {
    let srgb = unpack_rgb565_srgb(packed);
    [
        srgb_channel_to_linear(srgb[0]),
        srgb_channel_to_linear(srgb[1]),
        srgb_channel_to_linear(srgb[2]),
    ]
}

pub fn extract_surface_subvoxels_16(occupancy: &[u32; SUBVOXEL_OCCUPANCY_WORDS]) -> Vec<[i32; 3]> {
    let mut surface = Vec::new();
    for y in 0..SUBVOXEL_GRID_DIMENSION {
        for z in 0..SUBVOXEL_GRID_DIMENSION {
            let row = occupancy_row_u16(occupancy, y, z);
            if row == 0 {
                continue;
            }
            let exposed_x_neg = row & !(row << 1);
            let exposed_x_pos = row & !(row >> 1);
            let exposed_z_neg = if z == 0 {
                row
            } else {
                row & !occupancy_row_u16(occupancy, y, z - 1)
            };
            let exposed_z_pos = if z + 1 == SUBVOXEL_GRID_DIMENSION {
                row
            } else {
                row & !occupancy_row_u16(occupancy, y, z + 1)
            };
            let exposed_y_neg = if y == 0 {
                row
            } else {
                row & !occupancy_row_u16(occupancy, y - 1, z)
            };
            let exposed_y_pos = if y + 1 == SUBVOXEL_GRID_DIMENSION {
                row
            } else {
                row & !occupancy_row_u16(occupancy, y + 1, z)
            };
            let mut exposed_mask = exposed_x_neg
                | exposed_x_pos
                | exposed_z_neg
                | exposed_z_pos
                | exposed_y_neg
                | exposed_y_pos;
            while exposed_mask != 0 {
                let x = exposed_mask.trailing_zeros() as i32;
                surface.push([x, y as i32, z as i32]);
                exposed_mask &= exposed_mask - 1;
            }
        }
    }
    surface
}

fn occupancy_row_u16(occupancy: &[u32; SUBVOXEL_OCCUPANCY_WORDS], y: usize, z: usize) -> u16 {
    let word = occupancy[(y << 3) | (z >> 1)];
    if (z & 1) == 0 {
        (word & 0xFFFF) as u16
    } else {
        (word >> 16) as u16
    }
}

fn srgb_channel_to_linear(channel: f32) -> f32 {
    if channel <= 0.04045 {
        channel / 12.92
    } else {
        ((channel + 0.055) / 1.055).powf(2.4)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_subvoxel_struct_sizes_and_alignment() {
        assert_eq!(size_of::<SubvoxelGridHeader>(), 16);
        assert_eq!(align_of::<SubvoxelGridHeader>(), 4);
        assert_eq!(size_of::<SubvoxelSlotGpu>(), 10_768);
        assert_eq!(align_of::<SubvoxelSlotGpu>(), 4);
    }

    #[test]
    fn test_empty_grid() {
        let mut grid = SubvoxelSlotGpu::new_boxed();
        grid.rebuild_header();
        assert_eq!(grid.header.occupied_count, 0);
        assert_eq!(grid.header.coarse_mask, [0, 0]);
        assert_eq!(grid.unpacked_bounds(), None);
        assert!(extract_surface_subvoxels_16(&grid.occupancy).is_empty());
    }

    #[test]
    fn test_full_grid_and_surface_count() {
        let mut grid = SubvoxelSlotGpu::new_boxed();
        let white = pack_rgb565_srgb(255, 255, 255);
        for y in 0..16u32 {
            for z in 0..16u32 {
                for x in 0..16u32 {
                    grid.set_voxel(x, y, z, white, SUBVOXEL_ALPHA_OPAQUE);
                }
            }
        }
        grid.rebuild_header();
        assert_eq!(grid.header.occupied_count, 4096);
        assert_eq!(grid.header.coarse_mask, [u32::MAX, u32::MAX]);
        assert_eq!(grid.unpacked_bounds(), Some(([0, 0, 0], [15, 15, 15])));
        assert_ne!(
            grid.header.packed_bounds_and_flags & SUBVOXEL_HEADER_FLAG_HAS_OPAQUE,
            0
        );
        assert_eq!(
            grid.header.packed_bounds_and_flags & SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT,
            0
        );
        let surface = extract_surface_subvoxels_16(&grid.occupancy);
        assert_eq!(surface.len(), 16 * 16 * 16 - 14 * 14 * 14);
    }

    #[test]
    fn test_corners_and_mixed_alpha() {
        let mut grid = SubvoxelSlotGpu::new_boxed();
        let corners = [
            (0, 0, 0),
            (15, 0, 0),
            (0, 15, 0),
            (15, 15, 0),
            (0, 0, 15),
            (15, 0, 15),
            (0, 15, 15),
            (15, 15, 15),
        ];
        for (index, &(x, y, z)) in corners.iter().enumerate() {
            let color = pack_rgb565_srgb((index * 30) as u8, 128, 255);
            let alpha = if index % 2 == 0 {
                SUBVOXEL_ALPHA_OPAQUE
            } else {
                7
            };
            grid.set_voxel(x, y, z, color, alpha);
            assert!(grid.is_occupied(x, y, z));
            assert_eq!(grid.read_color_rgb565(x, y, z), color);
            assert_eq!(grid.read_alpha4(x, y, z), alpha);
        }
        grid.rebuild_header();
        assert_eq!(grid.header.occupied_count, 8);
        assert_eq!(grid.unpacked_bounds(), Some(([0, 0, 0], [15, 15, 15])));
        assert_ne!(
            grid.header.packed_bounds_and_flags & SUBVOXEL_HEADER_FLAG_HAS_OPAQUE,
            0
        );
        assert_ne!(
            grid.header.packed_bounds_and_flags & SUBVOXEL_HEADER_FLAG_HAS_TRANSLUCENT,
            0
        );

        grid.set_voxel(0, 0, 0, 0xFFFF, 0);
        assert!(!grid.is_occupied(0, 0, 0));
        assert_eq!(grid.read_color_rgb565(0, 0, 0), 0);
        assert_eq!(grid.read_alpha4(0, 0, 0), 0);
    }

    #[test]
    fn test_checkerboard_surface_count() {
        let mut grid = SubvoxelSlotGpu::new_boxed();
        let green = pack_rgb565_srgb(32, 200, 64);
        for y in 0..16u32 {
            for z in 0..16u32 {
                for x in 0..16u32 {
                    if (x + y + z) % 2 == 0 {
                        grid.set_voxel(x, y, z, green, SUBVOXEL_ALPHA_OPAQUE);
                    }
                }
            }
        }
        grid.rebuild_header();
        assert_eq!(grid.header.occupied_count, 2048);
        assert_eq!(extract_surface_subvoxels_16(&grid.occupancy).len(), 2048);
    }

    #[test]
    fn test_rgb565_srgb_to_linear() {
        let black = unpack_rgb565_linear(pack_rgb565_srgb(0, 0, 0));
        assert_eq!(black, [0.0, 0.0, 0.0]);
        let white = unpack_rgb565_linear(pack_rgb565_srgb(255, 255, 255));
        for channel in white {
            assert!((channel - 1.0).abs() < 1e-5);
        }
        let mid_gray = unpack_rgb565_linear(pack_rgb565_srgb(128, 128, 128));
        assert!(mid_gray[1] > 0.18 && mid_gray[1] < 0.25);
        let low = unpack_rgb565_linear(pack_rgb565_srgb(64, 64, 64));
        let high = unpack_rgb565_linear(pack_rgb565_srgb(192, 192, 192));
        for axis in 0..3 {
            assert!(low[axis] < mid_gray[axis]);
            assert!(mid_gray[axis] < high[axis]);
        }
    }
}
