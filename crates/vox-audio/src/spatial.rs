use std::f32::consts::FRAC_PI_4;

const REFERENCE_DISTANCE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Listener {
    pub position: [f32; 3],
    pub right: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialGain {
    pub gain: f32,
    pub pan: f32,
    pub distance: f32,
}

impl Default for Listener {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            right: [1.0, 0.0, 0.0],
        }
    }
}

impl Listener {
    pub fn from_direction(position: [f32; 3], direction: [f32; 3]) -> Self {
        let length = (direction[0] * direction[0] + direction[2] * direction[2]).sqrt();
        let right = if length > 1.0e-4 {
            [-direction[2] / length, 0.0, direction[0] / length]
        } else {
            Self::default().right
        };
        Self { position, right }
    }

    pub fn locate(&self, source: [f32; 3], radius: f32) -> SpatialGain {
        let offset: [f32; 3] = std::array::from_fn(|axis| source[axis] - self.position[axis]);
        let distance = offset.iter().map(|axis| axis * axis).sum::<f32>().sqrt();
        let lateral = offset
            .iter()
            .zip(self.right)
            .map(|(axis, right)| axis * right)
            .sum::<f32>();
        let spread = (distance / REFERENCE_DISTANCE).min(1.0);
        SpatialGain {
            gain: distance_gain(distance, radius),
            pan: lateral / distance.max(1.0e-4) * spread,
            distance,
        }
    }
}

pub(crate) fn pan_gains(pan: f32) -> [f32; 2] {
    let angle = (pan.clamp(-1.0, 1.0) + 1.0) * FRAC_PI_4;
    [angle.cos(), angle.sin()]
}

fn distance_gain(distance: f32, radius: f32) -> f32 {
    if distance >= radius {
        return 0.0;
    }
    let inverse = REFERENCE_DISTANCE / distance.max(REFERENCE_DISTANCE);
    let edge = (distance / radius).powi(4);
    inverse * (1.0 - edge) * (1.0 - edge)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_on_the_right_pans_right_and_fades_with_distance() {
        let listener = Listener::from_direction([0.0; 3], [0.0, 0.0, -1.0]);
        assert!((listener.right[0] - 1.0).abs() < 1.0e-6);
        let near = listener.locate([4.0, 0.0, 0.0], 24.0);
        let far = listener.locate([16.0, 0.0, 0.0], 24.0);
        assert!(near.pan > 0.99);
        assert!(near.gain > far.gain && far.gain > 0.0);
        assert_eq!(listener.locate([24.0, 0.0, 0.0], 24.0).gain, 0.0);
        let [left, right] = pan_gains(near.pan);
        assert!(right > 0.99 && left < 0.01);
        assert!(listener.locate([-4.0, 0.0, 0.0], 24.0).pan < -0.99);
    }

    #[test]
    fn source_at_the_listener_is_centered() {
        let sound = Listener::default().locate([0.0; 3], 10.0);
        assert_eq!(sound.pan, 0.0);
        assert_eq!(sound.gain, 1.0);
    }
}
