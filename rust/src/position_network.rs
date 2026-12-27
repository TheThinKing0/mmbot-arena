use super::{LOGS, MEANS};

mod weights {
    include!("position_network_weights.rs");
}

fn dot<const N: usize>(w: &[f32; N], x: &[f32; N]) -> f32 {
    w.iter().zip(x).map(|(w, x)| w * x).sum()
}

fn layer<const IN: usize, const OUT: usize>(w: &[[f32; IN]; OUT], b: &[f32; OUT], x: &[f32; IN]) -> [f32; OUT] {
    std::array::from_fn(|i| {
        let z = dot(&w[i], x) + b[i];
        z / (1.0 + (-z).exp())
    })
}

fn half(x: &[f32; LOGS + MEANS]) -> f32 {
    use weights::*;
    let first = layer(&FIRST, &FIRST_BIAS, x);
    let second = layer(&SECOND, &SECOND_BIAS, &first);
    dot(&OUTPUT, &second)
}

/// Same terms as the fitted score. Applying one model to both views makes
/// switching sides reverse the log odds, including for unequal forces.
pub(super) fn log_odds(terms: &[f64; LOGS + MEANS]) -> f64 {
    let x = std::array::from_fn(|i| (terms[i] as f32 * weights::SCALE[i]).clamp(-6.0, 6.0));
    f64::from(half(&x) - half(&x.map(|a| -a)))
}
