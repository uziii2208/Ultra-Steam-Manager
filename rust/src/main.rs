use ultra_steam_manager::APP_VERSION;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("ultra-steam-manager {APP_VERSION}");
    } else {
        println!("Usage: ultra-steam-manager [--version]");
    }
}
