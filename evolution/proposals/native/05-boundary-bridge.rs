const DESIGNED: Option<Design> = Some(Design {
    digest: "61818eedcd9635704e03c669e9da1c28df719d92c026fbbf253ef37d77b9fdbc",
    strategy: Strategy::Greedy,
    anchor: Anchor::Random,
    features: 350,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v3 = checked((input.anchor).max(input.last))?;
    let v4 = checked((v3).ln_1p())?;
    let v6 = checked(v4 * 0.45_f64)?;
    let v7 = checked(0.0_f64 - v6)?;
    let v11 = checked(1.0_f64 + input.anchor)?;
    let v12 = checked(input.last / v11)?;
    let v13 = checked((v12).ln_1p())?;
    let v15 = checked(v13 * 0.69_f64)?;
    let v16 = checked(v7 - v15)?;
    let v19 = checked((input.saving).max(0.0_f64))?;
    let v22 = checked(1.0_f64 + input.depot)?;
    let v23 = checked(v19 / v22)?;
    let v24 = checked((v23).ln_1p())?;
    let v26 = checked(v24 * 0.72_f64)?;
    let v27 = checked(v16 + v26)?;
    let v30 = checked(input.same_route * 0.32_f64)?;
    let v31 = checked(v27 - v30)?;
    let v34 = checked(input.noise * 0.24_f64)?;
    let v35 = checked(v31 + v34)?;
    checked(v35)
}
