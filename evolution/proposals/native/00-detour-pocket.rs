const DESIGNED: Option<Design> = Some(Design {
    digest: "7797f0ac34f081415ca7dc081209eff876a1ca85508fae3207dfb60ece5cbf5d",
    strategy: Strategy::Rank,
    anchor: Anchor::Random,
    features: 277,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v2 = checked((input.saving).max(0.0_f64))?;
    let v5 = checked(1.0_f64 + input.anchor)?;
    let v6 = checked(v2 / v5)?;
    let v7 = checked((v6).ln_1p())?;
    let v9 = checked(v7 * 0.55_f64)?;
    let v11 = checked((input.anchor).ln_1p())?;
    let v13 = checked(v11 * 0.7_f64)?;
    let v14 = checked(v9 - v13)?;
    let v16 = checked((input.demand).ln_1p())?;
    let v18 = checked(v16 * 0.15_f64)?;
    let v19 = checked(v14 + v18)?;
    let v22 = checked(input.noise * 0.35_f64)?;
    let v23 = checked(v19 + v22)?;
    checked(v23)
}
