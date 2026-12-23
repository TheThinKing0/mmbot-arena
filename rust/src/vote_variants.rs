// Votes with one proposal or judge left out; arm 0 is the full vote.
pub fn decide_variant(arm: u8, picks: [usize;3], ids: &[usize], scores: &[Vec<f64>]) -> usize {
    assert!(arm <= 8);
    let cols: Vec<usize> = (0..ids.len()).filter(|&j| {
        picks.iter().enumerate().any(|(p, &id)| id == ids[j] && p+1 != arm as usize)
    }).collect();
    let rank = |j: usize| {
        let mut total = 0_i32;
        for (k, row) in scores.iter().enumerate() {
            if k+4 == arm as usize || (arm == 8 && k == 1) { continue; }
            for &i in &cols {
                total += i32::from(row[j] > row[i]) - i32::from(row[j] < row[i]);
            }
        }
        total
    };
    let j = cols.iter().copied().max_by(|&a,&b| {
        rank(a).cmp(&rank(b)).then_with(|| {
            if arm >= 7 { std::cmp::Ordering::Equal }
            else { scores[1][a].partial_cmp(&scores[1][b]).unwrap() }
        }).then_with(|| ids[b].cmp(&ids[a]))
    }).unwrap();
    ids[j]
}
