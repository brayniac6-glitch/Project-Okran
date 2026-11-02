//! A building record's use nodes (F036234 / F038256), and how many records have them:
//! `cargo run -p kenshi-world --example use_nodes -- <install> [name...]`
use kenshi_data::{GameDataContainer, ItemType};
use kenshi_io::mods::Install;

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let mut order = Install::new(&a[0]).load_order().unwrap();
    order.files.retain(|f| f.core);
    let data = GameDataContainer::load(&order).unwrap();
    let mut with = 0;
    let mut all = 0;
    let mut recs: Vec<_> = data.of_type(ItemType::Building).collect();
    recs.sort_by(|x, y| x.string_id.cmp(&y.string_id));
    for b in recs {
        all += 1;
        let n = kenshi_world::nodes::use_nodes(&data, b);
        // FUNC=1: each record with a functionality (the sim's furniture), its function and use
        // node count (F037744 takes the nearest free node only with two or more)
        if std::env::var("FUNC").is_ok()
            && let Some((function, ops, range)) = kenshi_world::furniture::functionality(&data, b)
        {
            println!("func {function:>3} ops {ops} range {range:>5} nodes {:>2} | {}", n.len(), b.name);
        }
        if !n.is_empty() {
            with += 1;
            if std::env::var("LIST").is_ok() {
                let inner = b.bools.get("is interior furniture").copied().unwrap_or(false);
                println!("{} | interior {inner} | {} nodes | cat {:?}", b.name, n.len(), b.strings.get("building category"));
            }
        }
        if a[1..].iter().any(|s| s == &b.name) {
            println!("{} ({}) scale {}: {} use nodes", b.name, b.string_id, kenshi_world::building_scale(b), n.len());
            for (p, r, boxed) in n {
                println!("  at {:?} turn {:?} boxed {boxed}", p.map(|v| (v * 10.0).round() / 10.0), r.map(|v| (v * 1000.0).round() / 1000.0));
            }
        }
    }
    println!("{with} of {all} BUILDING records have use nodes");
}
