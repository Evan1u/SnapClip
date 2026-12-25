//! Tells a game's executable from other programs that fill the screen.

/// Folders where stores and launchers put games, as part of a lower-case path.
const FOLDERS: [&str; 14] = [
    "\\steamapps\\common\\",
    "\\epic games\\",
    "\\riot games\\",
    "\\xboxgames\\",
    "\\ea games\\",
    "\\origin games\\",
    "\\ubisoft game launcher\\games\\",
    "\\gog galaxy\\games\\",
    "\\gog games\\",
    "\\rockstar games\\",
    "\\battle.net games\\",
    "\\wegameapps\\",
    "\\mihoyo launcher\\games\\",
    "\\hoyoplay\\games\\",
];

/// Windows can take these for games when the Game Bar was opened over them.
const NEVER: [&str; 10] = [
    "chrome.exe", "msedge.exe", "firefox.exe", "brave.exe", "opera.exe", "vlc.exe", "potplayermini64.exe", "mpc-hc64.exe",
    "powerpnt.exe", "wpp.exe",
];

/// `known` are the paths that Windows itself lists as games.
pub fn is_game(path: &str, known: impl IntoIterator<Item = String>) -> bool {
    let path = path.to_lowercase();
    if NEVER.contains(&path.rsplit('\\').next().unwrap_or_default()) {
        return false;
    }
    FOLDERS.iter().any(|f| path.contains(f)) || known.into_iter().any(|k| k.to_lowercase() == path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_games_from_other_programs() {
        let known = || ["D:\\Play\\Own.exe".to_string(), "C:\\Apps\\chrome.exe".to_string()];
        assert!(is_game("D:\\SteamLibrary\\steamapps\\common\\Dota 2\\game\\bin\\win64\\dota2.exe", known()));
        assert!(is_game("C:\\Riot Games\\VALORANT\\live\\VALORANT.exe", []));
        assert!(is_game("d:\\play\\own.EXE", known()));
        assert!(!is_game("D:\\Play\\Other.exe", known()));
        assert!(!is_game("C:\\Apps\\chrome.exe", known()));
        assert!(!is_game("C:\\Program Files\\Microsoft Office\\root\\Office16\\POWERPNT.EXE", []));
    }
}
