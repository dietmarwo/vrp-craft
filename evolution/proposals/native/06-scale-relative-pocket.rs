const DESIGNED: Option<Design> = Some(Design {
    digest: "24f70adddcf8c9d00b01805374ee4a2224bc74c7666c747b9d1559882000f442",
    strategy: Strategy::Rank,
    anchor: Anchor::Random,
    features: 23,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v4 = checked(1.0_f64 + input.depot)?;
    let v5 = checked(input.anchor / v4)?;
    let v6 = checked((v5).ln_1p())?;
    let v8 = checked(v6 * 2.0_f64)?;
    let v9 = checked(0.0_f64 - v8)?;
    let v12 = checked((input.saving).max(0.0_f64))?;
    let v15 = checked(1.0_f64 + input.depot)?;
    let v16 = checked(v12 / v15)?;
    let v17 = checked((v16).ln_1p())?;
    let v19 = checked(v17 * 0.9_f64)?;
    let v20 = checked(v9 + v19)?;
    let v22 = checked((input.demand).ln_1p())?;
    let v24 = checked(v22 * 0.12_f64)?;
    let v25 = checked(v20 + v24)?;
    checked(v25)
}
