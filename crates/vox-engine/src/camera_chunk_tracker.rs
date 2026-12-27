use crate::voxel_engine::chunk_coordinate_from_world;
use crate::voxel_types::{CHUNK_SIZE, ChunkCoordinate};

const CHUNK_BORDER_MARGIN_VOXELS: f32 = 2.0;

#[derive(Clone, Copy, Debug, Default)]
pub struct CameraChunkTracker {
    current: Option<ChunkCoordinate>,
}

impl CameraChunkTracker {
    pub fn follow(&mut self, camera_position: [f32; 3]) -> ChunkCoordinate {
        let containing = chunk_coordinate_from_world(camera_position);
        let next = match self.current {
            Some(current) if is_within_margin(current, camera_position) => current,
            _ => containing,
        };
        self.current = Some(next);
        next
    }
}

fn is_within_margin(chunk: ChunkCoordinate, position: [f32; 3]) -> bool {
    chunk.iter().zip(position).all(|(&coordinate, value)| {
        let lower_bound = (coordinate * CHUNK_SIZE) as f32 - CHUNK_BORDER_MARGIN_VOXELS;
        let upper_bound = ((coordinate + 1) * CHUNK_SIZE) as f32 + CHUNK_BORDER_MARGIN_VOXELS;
        value >= lower_bound && value < upper_bound
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_chunk_while_the_camera_jitters_on_a_border() {
        let mut tracker = CameraChunkTracker::default();
        assert_eq!(tracker.follow([2048.0, 96.0, 2048.0]), [64, 3, 64]);
        for position in [
            [2047.9999, 96.0, 2048.0],
            [2048.0, 95.9999, 2047.9999],
            [2048.0, 94.4, 2048.0],
            [2046.5, 97.5, 2049.0],
        ] {
            assert_eq!(tracker.follow(position), [64, 3, 64]);
        }
    }

    #[test]
    fn follows_the_camera_past_the_margin_and_keeps_the_new_chunk() {
        let mut tracker = CameraChunkTracker::default();
        assert_eq!(tracker.follow([1.0, 10.0, -1.0]), [0, 0, -1]);
        assert_eq!(tracker.follow([-1.9, 10.0, -1.0]), [0, 0, -1]);
        assert_eq!(tracker.follow([-2.1, 10.0, -1.0]), [-1, 0, -1]);
        assert_eq!(tracker.follow([1.0, 10.0, -1.0]), [-1, 0, -1]);
        assert_eq!(tracker.follow([2.0, 10.0, -1.0]), [0, 0, -1]);
    }

    #[test]
    fn distant_teleport_selects_the_destination_chunk() {
        let mut tracker = CameraChunkTracker::default();
        tracker.follow([0.5, 93.8, 0.5]);
        assert_eq!(tracker.follow([1728.0, 175.0, 576.0]), [54, 5, 18]);
    }
}
