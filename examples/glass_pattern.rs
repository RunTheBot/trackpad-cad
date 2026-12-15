fn main() {
    let view = rune::AppSpec::new(
        "Glass test pattern",
        (1100., 780.),
        || (),
        |_, _| {
            let mut bars = rune::row().w_full().h_full();
            for i in 0..16 {
                let c = ["#0072CC", "#049878", "#EE7658", "#FFEAB8"][i % 4];
                bars = bars.child(
                    rune::col()
                        .grow(1.)
                        .h_full()
                        .fill(rune::color::hex(c).unwrap()),
                );
            }
            bars
        },
    );
    rune::App::new(view).cpu_first(rune::CpuFirst::Only).run();
}
