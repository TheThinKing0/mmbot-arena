// Written by arena/livebot/tools/position_score/export.py. Logistic fit on finished games; `count` and the rest in the order of `sides`.
const LOGS: usize = 18;
const MEANS: usize = 32;
const WORST: usize = 30;
/// Weight of the logarithm of the sides' ratio, and the small amount added to both sides first.
const LOG_WEIGHTS: [(f64, f64); LOGS] = [
    (1.5632, 90.1), // value_x_points
    (1.0027, 13.1), // points
    (0.1628, 5.24), // structure
    (0.0535, 0.057), // count
    (-0.0399, 2.22), // center
    (-0.0469, 3.12), // side_torsos
    (-0.0453, 1.42), // weak_torso
    (0.2531, 1.67), // weak_leg
    (0.1045, 1.09), // rear
    (-0.0152, 0.625), // head
    (-0.7934, 1.1), // guns_near
    (1.7544, 0.961), // cooled_near
    (-0.5097, 0.554), // guns_mid
    (0.4134, 0.497), // cooled_mid
    (0.339, 0.103), // guns_far
    (-0.3085, 0.0984), // cooled_far
    (0.1331, 0.356), // fire_now
    (0.6685, 0.201), // speed
];
const MEAN_WEIGHTS: [f64; MEANS] = [
    -0.2492, // prone
    0.5182, // down
    0.3727, // immobile
    -0.1637, // heat_5
    -0.3954, // heat_14
    -0.23, // pilot_hits
    0.0346, // gunnery
    -0.0617, // piloting
    -0.2178, // engine_hits
    -0.9468, // gyro_hits
    -1.0834, // sensor_hits
    0.0261, // leg_damage
    -0.6492, // leg_lost
    0.8511, // torso_lost
    -0.3315, // ct_open
    -0.107, // torso_open
    -0.1116, // leg_open
    -0.2972, // head_open
    0.1539, // ct_share
    -0.0091, // ct_struct
    0.7966, // worst_share
    -0.1599, // ammo_at_risk
    -0.1033, // ammo_no_case
    -0.6989, // ammo_low
    0.0159, // woods
    0.0031, // water
    -0.0311, // elevation
    -0.2913, // shot_share
    -0.0236, // enemy_sees_rear
    -0.0174, // enemy_sees_flank
    0.4634, // shooters_on_worst
    -0.0051, // near_enemy
];
