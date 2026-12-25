//! What language a few words are in. A detector that counts letters needs a
//! paragraph for that; a sign or a caption has only some words, but most of
//! those have one of a language's small words in it, its own letters, or what
//! signs say.

/// Language, its words, and letters that (nearly) only it has.
const KNOWN: &[(&str, &str, &str)] = &[
    ("en", "the and of to in is for with on are this that you your at by from it be not or no we our can please open closed exit entrance", ""),
    ("de", "der die das und ist nicht ein eine mit auf für von zu den dem im sie wir bitte des sich auch bei nur oder ihre ihr hier kein keine am zum zur werden wird haften verboten ausgang notausgang eingang geöffnet geschlossen achtung straße", "ß"),
    ("nl", "de het een en van is niet op voor met te zijn aan bij ook naar deze dit uw je wij hier geen alleen worden wordt om dat of uit tot verboden uitgang nooduitgang ingang geopend gesloten pas alstublieft", ""),
    ("fr", "le la les des et est un une du dans pour sur pas avec au aux ce cette vous nous ne en par qui que de à il elle ou votre sortie entrée interdit ouvert fermé défense attention", "œ"),
    ("es", "el la los las y es un una de en para con no por del al se su que más esta este lo como sin o salida entrada prohibido abierto cerrado favor", "ñ¿¡"),
    ("it", "il la le gli e è di un una per con non del della dei che in sono al alla nel si da questo questa uscita entrata ingresso vietato aperto chiuso attenzione divieto", ""),
    ("pt", "o a os as e é um uma de do da dos das em no na para com não por ao que se seu sua mais saída entrada proibido aberto fechado", "ãõ"),
    ("ca", "el la els les i és un una de del dels per amb no que al en sense aquest aquesta sortida entrada prohibit obert tancat", ""),
    ("pl", "i w z na do nie się jest to że dla od po jak za przez ten lub tylko oraz wyjście wejście zakaz uwaga otwarte zamknięte wstęp wzbroniony proszę", "łąęśżź"),
    ("cs", "a v z na je se to že pro do ne by od jako nebo jen není východ vchod zákaz pozor otevřeno zavřeno vstup prosím", "řěů"),
    ("sk", "a v z na je sa to že pre do nie od ako alebo len nie východ vchod zákaz pozor otvorené zatvorené vstup prosím", "ľĺŕ"),
    ("sv", "och att det som en på är av för med inte den till ett om har vi du från eller ej utgång ingång förbjudet öppet stängt", ""),
    ("da", "og at det som en på er af for med ikke den til et om har vi du fra eller udgang indgang forbudt åbent lukket", ""),
    ("nb", "og at det som en på er av for med ikke den til et om har vi du fra eller utgang inngang forbudt åpent stengt", ""),
    ("fi", "ja on ei se että oli ovat tai kun myös vain tämä uloskäynti sisäänkäynti kielletty avoinna suljettu", ""),
    ("hu", "a az és nem egy hogy is van ez csak vagy meg kijárat bejárat tilos nyitva zárva kérjük", "őű"),
    ("ro", "și de la în nu cu un o pe este care din pentru sunt sau mai ieșire intrare interzis deschis închis", "țșă"),
    ("tr", "ve bir bu için ile de da değil çok var olan veya çıkış giriş yasak yasaktır açık kapalı lütfen dikkat", "ğıİ"),
    ("hr", "i u je na se da za su s od ne kao ili samo izlaz ulaz zabranjeno otvoreno zatvoreno molimo", "đ"),
    ("sl", "in v je na se da za so z od ne kot ali samo izhod vhod prepovedano odprto zaprto prosimo", ""),
    ("et", "ja on ei see et oma või ka kui väljapääs sissepääs keelatud avatud suletud", ""),
    ("lt", "ir į iš yra su kad ne ar tik išėjimas įėjimas draudžiama atidaryta uždaryta", "ėįų"),
    ("lv", "un ir no ar uz par ka ne vai tikai izeja ieeja aizliegts atvērts slēgts", "ķļņģ"),
    ("id", "dan yang di ini itu dengan untuk tidak dari ke pada adalah atau keluar masuk dilarang buka tutup", ""),
    ("vi", "và là của không cho có được các một này trong với cấm lối ra vào mở đóng cửa", "ơưđ"),
    ("ru", "и в не на что с по для это от из за к или только нет выход вход запрещено открыто закрыто внимание", "ыэъ"),
    ("uk", "і в не на що з до для це від та за або тільки немає вихід вхід заборонено відчинено зачинено увага", "їєґ"),
    ("bg", "и в не на че с по за от да се е или само изход вход забранено отворено затворено внимание", ""),
    ("sr", "и у је на се да за су с од не као или само излаз улаз забрањено отворено затворено", "ђћџљњј"),
];

/// Letters that say it by themselves.
fn script(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        0x3040..=0x30ff => "ja",
        0xac00..=0xd7af | 0x1100..=0x11ff => "ko",
        0x0370..=0x03ff => "el",
        0x0590..=0x05ff => "he",
        0x0e00..=0x0e7f => "th",
        0x0980..=0x09ff => "bn",
        0x0a80..=0x0aff => "gu",
        0x0b80..=0x0bff => "ta",
        0x0c00..=0x0c7f => "te",
        0x0c80..=0x0cff => "kn",
        0x0d00..=0x0d7f => "ml",
        _ => return None,
    })
}

/// The language, as a code (`de`), when the words leave no doubt.
pub fn language(text: &str) -> Option<&'static str> {
    let letters: Vec<char> = text.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.is_empty() {
        return None;
    }
    // one sign in Japanese letters makes all of it Japanese
    let han = letters.iter().filter(|c| (0x3400..=0x9fff).contains(&(**c as u32))).count();
    for code in ["ja", "ko", "el", "he", "th", "bn", "gu", "ta", "te", "kn", "ml"] {
        let n = letters.iter().filter(|c| script(**c) == Some(code)).count();
        if n * 2 > letters.len() || code == "ja" && n > 0 && (n + han) * 2 > letters.len() {
            return Some(code);
        }
    }
    if han * 2 > letters.len() {
        // (signs that are written so in one of the two only)
        let old = letters.iter().filter(|c| "這個們來時說國對會學為發長東車門開關電話馬魚鳥麵號業務經濟區請點單買賣內靜園場線機館灣樓處進勿".contains(**c) && **c != '勿' && **c != '內').count();
        return Some(if old > 0 { "zh-Hant" } else { "zh-Hans" });
    }
    let small = text.to_lowercase();
    let words: Vec<&str> = small.split(|c: char| !c.is_alphabetic()).filter(|w| !w.is_empty()).collect();
    let mut found: Vec<(usize, &str)> = KNOWN.iter().map(|(code, known, own)| {
        let hits = words.iter().filter(|w| known.split(' ').any(|k| k == **w)).count();
        let own = small.chars().filter(|c| own.contains(*c)).count().min(2);
        (hits + own * 2, *code)
    }).collect();
    found.sort_by_key(|f| std::cmp::Reverse(f.0));
    let ((best, code), next) = (found[0], found[1].0);
    // one small word in a long text can be a name
    (best > next && best * 8 >= words.len()).then_some(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_few_words() {
        for (text, code) in [
            ("Das Betreten der Baustelle ist strengstens verboten", "de"),
            ("Notausgang", "de"),
            ("Eltern haften für ihre Kinder", "de"),
            ("Le chat est sur la table", "fr"),
            ("SORTIE DE SECOURS", "fr"),
            ("Pas op voor de hond", "nl"),
            ("Geen toegang voor bezoekers van dit gebouw", "nl"),
            ("Vietato fumare", "it"),
            ("Prohibido el paso", "es"),
            ("É proibido estacionar", "pt"),
            ("Zakaz wstępu", "pl"),
            ("No smoking in this area please", "en"),
            ("Вход только для персонала", "ru"),
            ("Вхід лише для персоналу", "uk"),
            ("関係者以外立ち入り禁止です", "ja"),
            ("출구", "ko"),
            ("请勿吸烟", "zh-Hans"),
            ("請勿停車", "zh-Hant"),
            ("Έξοδος", "el"),
        ] {
            assert_eq!(language(text), Some(code), "{text}");
        }
        for text in ["", "12:30", "Menu", "IKEA", "la", "Taxi 24"] {
            assert_eq!(language(text), None, "{text}");
        }
    }
}
