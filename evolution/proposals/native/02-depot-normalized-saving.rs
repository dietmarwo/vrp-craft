const DESIGNED: Option<Design> = Some(Design {
    digest: "33c2e1a67eac2c2572ed0cfaae7ec4f36666d731e6efb34ac4303d9501f81dcf",
    strategy: Strategy::Rank,
    anchor: Anchor::Random,
    features: 23,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v2 = checked((input.anchor).ln_1p())?;
    let v3 = checked(0.0_f64 - v2)?;
    let v6 = checked((input.saving).max(0.0_f64))?;
    let v9 = checked(1.0_f64 + input.depot)?;
    let v10 = checked(v6 / v9)?;
    let v11 = checked((v10).ln_1p())?;
    let v13 = checked(v11 * 0.9_f64)?;
    let v14 = checked(v3 + v13)?;
    let v16 = checked((input.demand).ln_1p())?;
    let v18 = checked(v16 * 0.12_f64)?;
    let v19 = checked(v14 + v18)?;
    checked(v19)
}
