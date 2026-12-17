use std::path::Path;

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(path) = args.next() else {
        eprintln!("Usage: ocr_probe <image-path|--language> [x y width height]");
        std::process::exit(2);
    };
    if path == "--language" {
        match fairy_platform::ocr_language() {
            Ok(language) => println!("{language}"),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        }
        return;
    }
    let crop = match (args.next(), args.next(), args.next(), args.next()) {
        (None, None, None, None) => None,
        (Some(x), Some(y), Some(width), Some(height)) => {
            match (x.parse(), y.parse(), width.parse(), height.parse()) {
                (Ok(x), Ok(y), Ok(width), Ok(height)) => Some(fairy_platform::Crop {
                    x,
                    y,
                    width,
                    height,
                }),
                _ => {
                    eprintln!("Crop coordinates must be unsigned integers.");
                    std::process::exit(2);
                }
            }
        }
        _ => {
            eprintln!("Provide all four crop coordinates.");
            std::process::exit(2);
        }
    };
    match fairy_platform::recognize_screenshot(Path::new(&path), crop) {
        Ok(text) => println!("{text}"),
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(1);
        }
    }
}
