const DESIGNED: Option<Design> = Some(Design {
    digest: "eb638956a08dd8bae3172e55704371139763cda12cc5798b213be9504adeba5f",
    strategy: Strategy::Greedy,
    anchor: Anchor::Random,
    features: 332,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v2 = checked((input.last).ln_1p())?;
    let v4 = checked(v2 * 0.8_f64)?;
    let v5 = checked(0.0_f64 - v4)?;
    let v7 = checked((input.anchor).ln_1p())?;
    let v9 = checked(v7 * 0.28_f64)?;
    let v10 = checked(v5 - v9)?;
    let v13 = checked(input.same_route * 0.45_f64)?;
    let v14 = checked(v10 - v13)?;
    let v17 = checked(input.noise * 0.28_f64)?;
    let v18 = checked(v14 + v17)?;
    checked(v18)
}
