//! Piece 11's scenes on the software GPU: each can be drawn, and gives the
//! same picture twice. How near it comes to WARP's is `opos-gpuscenes`' own
//! check (`10-scenes-against-warp`).

mod common;

#[test]
#[ignore = "waits: 11"]
fn every_scene_twice_the_same() {
    let cases = opos_gpuscenes::cases();
    assert!(cases.len() >= 40, "only {} scenes", cases.len());
    let device = common::device();
    let mut wrong = Vec::new();
    for case in &cases {
        let [first, second] = [0; 2].map(|_| opos_gpuscenes::run(&device, case));
        match (first, second) {
            (Ok(a), Ok(b)) if a == b => {}
            (Ok(_), Ok(_)) => wrong.push(format!("{}: two pictures", case.name)),
            (Err(e), _) | (_, Err(e)) => wrong.push(format!("{}: {e:?}", case.name)),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
