const DESIGNED: Option<Design> = Some(Design {
    digest: "df73c3b1dfc5bd65974d9f6680e3a4e608388becd303fb02c1e08bfcf67ad448",
    strategy: Strategy::Rank,
    anchor: Anchor::Random,
    features: 311,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v4 = checked(1.0_f64 + input.depot)?;
    let v5 = checked(input.anchor / v4)?;
    let v7 = checked(v5 - 0.65_f64)?;
    let v8 = checked((v7).abs())?;
    let v10 = checked(v8 * 1.5_f64)?;
    let v11 = checked(0.0_f64 - v10)?;
    let v13 = checked((input.demand).ln_1p())?;
    let v15 = checked(v13 * 0.42_f64)?;
    let v16 = checked(v11 + v15)?;
    let v19 = checked((input.saving).max(0.0_f64))?;
    let v22 = checked(1.0_f64 + input.successor)?;
    let v23 = checked(v19 / v22)?;
    let v24 = checked((v23).ln_1p())?;
    let v26 = checked(v24 * 0.36_f64)?;
    let v27 = checked(v16 + v26)?;
    let v30 = checked(input.noise * 0.65_f64)?;
    let v31 = checked(v27 + v30)?;
    checked(v31)
}
