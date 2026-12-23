
/// `atan2` with the same result on every system for lines along multiples of 30 degrees, where one unit in the last
/// place decides ties between hexsides. Elsewhere the system's own `atan2` is good enough.
trait SteadyAtan2 {
    fn steady_atan2(self, x: f64) -> f64;
}

impl SteadyAtan2 for f64 {
    #[inline]
    fn steady_atan2(self, x: f64) -> f64 {
        const STEP: f64 = std::f64::consts::FRAC_PI_6;
        let y = self;
        let near = y.atan2(x);
        let k = (near / STEP).round();
        if k == 0.0 && y == 0.0 || (near - k * STEP).abs() > 1e-9 {
            return near;
        }
        // k * pi / 6 and sqrt(3) / 2, each as a rounded value and its remainder.
        const TURN: [(f64, f64); 7] = [
            (0.0, 0.0),
            (0.5235987755982989, -5.360408832255455e-17),
            (1.0471975511965979, -1.072081766451091e-16),
            (1.5707963267948966, 6.123233995736766e-17),
            (2.0943951023931957, -2.144163532902182e-16),
            (2.6179938779914944, -4.597583668774144e-17),
            (3.141592653589793, 1.2246467991473532e-16),
        ];
        const ROOT: (f64, f64) = (0.8660254037844386, 5.0175421109034514e-17);
        const COS: [(f64, f64); 7] =
            [(1.0, 0.0), ROOT, (0.5, 0.0), (0.0, 0.0), (-0.5, 0.0), (-ROOT.0, -ROOT.1), (-1.0, 0.0)];
        fn product(a: f64, b: f64) -> (f64, f64) {
            let split = |v: f64| {
                let c = 134217729.0 * v;
                let high = c - (c - v);
                (high, v - high)
            };
            let p = a * b;
            let ((ah, al), (bh, bl)) = (split(a), split(b));
            (p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
        }
        let i = k.abs() as usize;
        let sign = if y < 0.0 { -1.0 } else { 1.0 };
        let (cos, sin) = (COS[i], [COS[3], COS[2], COS[1], COS[0], COS[1], COS[2], COS[3]][i]);
        let ((p, pe), (q, qe)) = (product(y.abs(), cos.0), product(x, sin.0));
        let off = ((p - q) + (pe - qe) + (y.abs() * cos.1 - x * sin.1)) / (x * x + y * y).sqrt();
        sign * (TURN[i].0 + (TURN[i].1 + off))
    }
}
