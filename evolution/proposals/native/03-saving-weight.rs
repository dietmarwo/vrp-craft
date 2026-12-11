const DESIGNED: Option<Design> = Some(Design {
    digest: "fe691fa885e783c61c4679e7914e84d728203e5bf1f3804c1a478b261bc61e80",
    strategy: Strategy::Rank,
    anchor: Anchor::Random,
    features: 20,
    score,
});
fn score(input: ScoreFeatures) -> Option<f64> {
    let v2 = checked(0.0_f64 - input.anchor)?;
    let v5 = checked(input.saving * 0.6_f64)?;
    let v6 = checked(v2 + v5)?;
    checked(v6)
}
