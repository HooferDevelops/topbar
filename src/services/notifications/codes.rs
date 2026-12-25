//! Finds the one-time code in a message, if it has one.
use regex::Regex;
use std::sync::LazyLock;

fn re(s: &str) -> Regex {
    Regex::new(s).expect("pattern")
}
macro_rules! pattern {
    ($name:ident, $($s:expr),+) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| re(&[$($s),+].concat()));
    };
}

// Phrases that name a one-time code by themselves.
pattern!(
    STRONG,
    r"(?i)(?:verification|verify|verifying|security|log[- ]?in|sign[- ]?in|sign[- ]?up|access|auth(?:entication|enticator|ori[sz]ation)?|confirmation|activation|validation|identification|pairing|device|registration|recovery|single[- ]use|temporary|2fa|two[- ](?:factor|step)|2[- ]step)(?: \p{L}+)?[ -](?:pass ?)?(?:code|pin)s?\b",
    r"|verification number|passcode|\b(?:one|single)[- ](?:time|use) (?:\p{L}+ )?(?:code|pass\p{L}*|pin)|\btemporary password|\b[smt]?otp\b|\b(?:m|i|sms-?)?tan\b|\b2fa\b",
    // Swedish, Norwegian, Danish
    r"|(?:verifi\p{L}+|säkerhets|sikker(?:heds|hets)|inloggnings|innloggings|login|engångs|engangs|bekräftelse|bekr[æe]ftelses|bekreftelses|aktiverings|aktiverings|autenti[sf]i\p{L}+|kontroll|kontrol|godkendelses)-?kod(?:en|e|er)?\b|engångslösenord\p{L}*|engangspassord\p{L}*|engangsadgangskode\p{L}*",
    // German, Dutch
    r"|(?:bestätigungs|sicherheits|verifizierungs|verifikations|anmelde|einmal|zugangs|freigabe|prüf|aktivierungs|authentifizierungs|login|verificatie|beveiligings|inlog|bevestigings|toegangs|controle)-?codes?\b|einmal-?(?:passwor|kennwor)t|eenmalige? (?:code|wachtwoord)",
    // French, Spanish, Portuguese, Italian, Catalan
    r"|code (?:de |d['’]|à |temporaire)(?:vérification|sécurité|confirmation|connexion|validation|accès|authentification|activation|usage unique)?|mot de passe (?:à usage unique|temporaire|unique)",
    r"|c[óo]digo (?:\p{L}+ )?(?:de |para )?(?:verifica\p{L}+|seguridad|segurança|confirma\p{L}+|acceso|acesso|inicio|autentica\p{L}+|activación|ativação|un solo uso|uso único|único|temporal|temporário|iniciar|entrar|login)|(?:contraseña|senha|clave) (?:temporal|temporária|de un solo uso|de uso único|dinámica)",
    r"|codice (?:di |d['’]|otp|temporaneo|monouso)(?:verifica|sicurezza|conferma|accesso|autenticazione|attivazione)?|codi de (?:verificació|seguretat)|password (?:temporanea|monouso)",
    // Finnish, Polish, Czech, Slovak, Hungarian, Romanian, Turkish
    r"|(?:vahvistus|turva|kirjautumis|kertakäyttö|varmennus|tunnistautumis)-?koodi\p{L}*|kertakäyttöinen \p{L}+",
    r"|kod(?:u|em)? (?:weryfikac\p{L}+|bezpieczeństwa|jednorazow\p{L}+|logowania|potwierdz\p{L}+|autoryzac\p{L}+|dostępu|sms)|hasło jednorazowe",
    r"|(?:ověřovací|overovací|bezpečnostní|bezpečnostný|jednorázov\p{L}+|potvrzovací|přihlašovací|prihlasovací|aktivační) (?:kód|heslo)|(?:ellenőrző|biztonsági|megerősítő|egyszeri|belépési) ?kód\p{L}*|cod(?:ul)? (?:t[ăa]u )?de (?:verificare|securitate|confirmare|acces|autentificare)",
    r"|(?:doğrulama|güvenlik|onay|giriş|aktivasyon) (?:kodu|şifresi)\p{L}*|tek kullanımlık \p{L}+",
    // Russian, Ukrainian, Bulgarian, Greek
    r"|код(?:ом|а)? (?:подтвержд\p{L}+|підтвердж\p{L}+|потвърж\p{L}+|безопасности|безпеки|доступа|доступу|авторизац\p{L}+|активац\p{L}+|верификац\p{L}+|для входа|для входу|входа|за вход|за потвърждение|за сигурност)|(?:проверочный|одноразов\p{L}+|перевірочний|секретный) (?:код|пароль)|κωδικ[όο]ς? (?:επαλήθευσης|ασφαλείας|επιβεβαίωσης|πρόσβασης|μίας χρήσης)",
    // Arabic, Hebrew, Persian, Hindi
    r"|(?:رمز|كود|کد) (?:ال)?(?:تحقق|تأكيد|تاكيد|دخول|أمان|تفعيل|مرور|تایید|تأیید|ورود)|קוד (?:ה)?(?:אימות|כניסה|גישה|אבטחה|חד[- ]פעמי)|सत्यापन कोड|ओटीपी|लॉगिन कोड",
    // Vietnamese, Indonesian, Thai
    r"|mã (?:xác (?:nhận|minh|thực)|bảo mật|đăng nhập|otp)|kode (?:verifikasi|otp|keamanan|konfirmasi|masuk|rahasia)|รหัส(?:ยืนยัน|ผ่าน|\s?otp|ความปลอดภัย)",
    // Chinese, Japanese, Korean
    r"|(?:验证|驗證|校验|校驗|动态|動態|安全|确认|確認|识别|登录|登入|認證|认证)(?:码|碼|代码|代碼|密码|密碼)|一次性(?:密码|密碼|代码)|(?:認証|確認|検証|ログイン|セキュリティ|二段階認証|本人確認)(?:コード|番号|キー)|ワンタイム(?:パスワード|コード)|暗証番号|(?:인증|확인|보안|로그인|승인) ?(?:번호|코드)|일회용 ?\p{L}+"
);

// The bare word for "code", alone or ending a compound. Needs the number right next to it.
pattern!(
    WEAK,
    r"(?i)\p{L}*(?:code|kod|kode|kód|koodi)(?:n|en|ene|et|s|u|unuz|unuzu|si)?\b|\bc[óo]digo\b|\bcodice\b|\bcodi\b|\bcodul?\b|\bpin(?:[- ]?\p{L}*)?\b|\bкода?\b|κωδικ[όο]ς|コード|代码|代碼|密码|密碼|코드|번호|رمز|كود|کد|קוד|कोड|รหัส|\bmã\b"
);

// "code" that means something else.
pattern!(
    OTHER,
    r"(?i)promo|discount|coupon|voucher|gift|rabatt|gutschein|réduction|descuento|desconto|sconto|kortingscode|kampanj|offer|referral|zip|post(?:al|kod|nummer|code|leitzahl)|area|country|landskod|ländercode|error|\bfel|fehler|erreur|\bstatus|exit|return|response|source|käll|quell|bar ?code|streck|strichcode|\bqr\b|dress|product|produkt|artikel|tracking|review|coverage|base|swift|\biata|colou?r|morse|vs ?code|claude code|building|\bpip|code (?:red|blue|black|orange)"
);

// The number belongs to something else.
pattern!(
    NOT_BEFORE,
    r"(?i)(?:\b(?:order|orders|ordrenr|bestell\p{L}*|beställning\p{L}*|ordre|commande|pedido|ordine|zamówieni\p{L}*|invoice|faktura|rechnung|facture|ticket|issue|bug|pr|pull request|case|ärende\p{L}*|tracking|parcel|package|paket|försändelse\p{L}*|shipment|sendung\p{L}*|booking|reservation|bokning\p{L}*|flight|flyg|vol|train|tåg|gate|room|rum|zimmer|flat|apt|call|ring|dial|tel|telefon|phone|anrufen|appelez|llame|reply|text|sms|to|card|kort\p{L}*|karte|carte|tarjeta|cartão|carta|account|konto\p{L}*|compte|cuenta|conta|ending(?: in| with)?|ends (?:in|with)|slutar på|endet auf|endend auf|terminant par|se terminant par|terminad[ao] en|version|build|ref(?:erence|erens)?|since|year|år|jahr|anno|año|copyright|room|port|line|page|sida|seite)[ .:#°º]*(?:(?:no|nr|num|number|nummer|id)[ .:#]*)?|[#*•xX…]+ ?|[$€£¥₹₽₩₺₴]\s?|\b(?:usd|eur|gbp|sek|nok|dkk|chf|jpy|inr|rs|kr|pln|aud|cad|brl|r\$)[ .]*|\+\d{0,3}[ -]?|[\\/@=&_])$"
);
pattern!(
    NOT_AFTER,
    r"(?i)^(?:\s?[$€£¥₹₽₩₺₴%‰°]|\s?(?:usd|eur|euros?|gbp|sek|nok|dkk|chf|jpy|inr|huf|czk|ron|try|ils|mxn|krw|cny|rmb|sgd|hkd|nzd|zar|btc|eth|kr|kronor|kroner|zł|pln|dollars?|pounds?|aud|cad|руб|円|元|원)\b|:-|,-|\s?(?:km|kg|m|mi|ft|cm|mm|g|lbs?|kwh|kcal|cal|gb|mb|kb|tb|mbps|px|hz|rpm|bpm|mah|w|v)\b|\s(?:min(?:ut\p{L}*|s)?|sec(?:ond\p{L}*|s)?|sek\p{L}*|hours?|timm\p{L}*|stunden|days?|dagar|tagen?|weeks?|steps?|steg|points?|poäng|punkte|lines?|rows?|files?|people|users?|followers?|views?|likes?|items?|messages?|results?|errors?|tests?|commits?|emails?|photos?|calories|miles|times|st|stk|stück|pcs)\b|[/\\@_])"
);

// Right before the number: "code: X", "code is X", "Code lautet X".
pattern!(
    LINK,
    r"(?i)^(?:|[^\d\n.!?]{0,40}?(?:[:：=→\-–—]|\b(?:is|are|är|ist|lautet|est|es|é|e|è|er|jest|to|on|je|este|is nu|on nyt|είναι)|は|が|是|为|為|은|는|이|가))\s*[»«„“”\x22'‘’`「『【\[(<*]*\s*$"
);
// Right after it: "X is your code".
pattern!(BACK, r"(?i)^[»«“”\x22'‘’`」』】\])>*]*\s*(?:is|är|ist|est|es|é|è|er|jest|to|on|je|este|är|=|-|–|—|:|は|が|是|为|為|은|는|—это|это)\s*[^\d\n.!?]{0,40}$");
pattern!(
    USE,
    r"(?i)(?:\b(?:use|enter|type|input|submit|using|ange|använd|skriv(?: in)?|fyll i|bruk|brug|indtast|tast(?: inn)?|benutzen?|verwenden?(?: sie)?|eingeben|geben sie|nutzen sie|saisissez|entrez|utilisez|tapez|ingrese|ingresa|introduce|introduzca|usa|use|digite|insira|inserisci|usa|gebruik|voer|käytä|syötä|użyj|wpisz|podaj|zadejte|girin|введите|используйте)\b[^\d\n.!?]{0,24})$"
);
pattern!(
    PURPOSE,
    r"(?i)sign[- ]?in|sign[- ]?up|log[- ]?in|log[- ]?on|\bverif|authenticat|confirm|inlogg|innlogg|logga in|logge inn|logge ind|bekräft|bekreft|bekræft|anmeld|bestätig|einloggen|connect|connexion|vérifi|iniciar|entrar|acceder|acessar|accedere|inloggen|zalogow|potwierdz|войти|входа|подтверд"
);
// Bookings and shops send lettered codes too.
pattern!(
    TRADE,
    r"(?i)\d ?%|discount|rabatt|\bsale\b|\bdeal|\boff\b|checkout|\bsave\b|free shipping|fri frakt|booking|\breserv|flight|itinerary|check-in|bokning|biljett|buchung|réservation|hotel|airbnb|\bstay\b|\btrip\b|boarding|\border|parcel|shipment|delivery|deliver|paket|sendung|livraison"
);

pattern!(URL, r"(?i)\b(?:https?://|www\.)\S+|[\w.+-]+@[\w-]+\.[\w.]+|\b[\w-]+(?:\.[\w-]+)+/\S*");
// "@example.com #123456", the format browsers and phones agree on.
pattern!(BOUND, r"(?m)^@[\w.-]+ #([A-Za-z0-9]{4,10})\b");
// Digits with single separators between them, as one unit.
pattern!(DIGITS, r"\d+(?:[ \u{a0}\u{2009}\u{202f}.\-–/:,]\d+)*");
pattern!(PREFIXED, r"\b[A-Z]{1,3}-(\d{4,8})\b");
pattern!(ALNUM, r"[A-Z0-9]+(?:-[A-Z0-9]+)?");
pattern!(MIXED, r"[A-Za-z0-9]{5,10}");

struct Candidate {
    code: String,
    from: usize,
    to: usize,
    /// Extra cost for unusual shapes.
    odd: usize,
    /// Reads as something else unless directly introduced as a code.
    shy: bool,
}

/// The code in a message, without separators between digit groups.
pub fn find(title: &str, body: &str) -> Option<String> {
    let text = format!("{title}\n{body}");
    if let Some(c) = BOUND.captures(&text) {
        return Some(c[1].to_string());
    }
    // Blank out links with the same number of bytes so offsets stay put.
    let text = URL.replace_all(&text, |c: &regex::Captures| " ".repeat(c[0].len())).into_owned();
    if text.len() > 4000 || !text.bytes().any(|b| b.is_ascii_digit()) && !text.bytes().any(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let words = keywords(&text);
    let trade = TRADE.is_match(&text);
    let alone = body.trim();
    let mut best: Option<(usize, String)> = None;
    for c in candidates(&text) {
        let (pre, post) = (&text[..c.from], &text[c.to..]);
        let letters = c.code.bytes().any(|b| b.is_ascii_alphabetic());
        if NOT_AFTER.is_match(post) || letters && trade {
            continue;
        }
        let mut cost = usize::MAX;
        for k in &words {
            let (gap, linked) = if k.to <= c.from {
                let g = &text[k.to..c.from];
                (g, LINK.is_match(g))
            } else if k.from >= c.to {
                let g = &text[c.to..k.from];
                (g, BACK.is_match(g))
            } else {
                continue;
            };
            let far = gap.chars().count();
            let breaks = gap.matches(['.', '!', '?', '。', '！', '？']).count();
            let near = far <= 3 || linked;
            let ok = match k.strong {
                true => near || !c.shy && far <= 90 && breaks <= 2,
                false => (near || far <= 44 && !gap.contains(['.', '!', '?', '\n']) && PURPOSE.is_match(gap)) && !(c.shy && far > 14),
            };
            // "to 482913", "card 4821": fine only when the code word itself leads there.
            if ok && (near && k.to <= c.from || !NOT_BEFORE.is_match(pre)) {
                cost = cost.min(far + 40 * breaks + if linked { 0 } else { 20 } + if k.strong { 0 } else { 5 });
            }
        }
        if cost == usize::MAX && !c.shy && !NOT_BEFORE.is_match(pre) {
            let after: String = post.chars().take(60).collect();
            if USE.is_match(pre) && PURPOSE.is_match(&after) {
                cost = 30;
            } else if alone.len() == c.to - c.from && text[c.from..].trim() == alone && PURPOSE.is_match(title) {
                cost = 40;
            }
        }
        if cost != usize::MAX {
            cost += c.odd;
            if best.as_ref().is_none_or(|b| cost < b.0) {
                best = Some((cost, c.code));
            }
        }
    }
    best.map(|b| b.1)
}

struct Keyword {
    from: usize,
    to: usize,
    strong: bool,
}

fn keywords(text: &str) -> Vec<Keyword> {
    let mut out: Vec<Keyword> = STRONG.find_iter(text).map(|m| Keyword { from: m.start(), to: m.end(), strong: true }).collect();
    for m in WEAK.find_iter(text) {
        if out.iter().any(|k| k.from < m.end() && m.start() < k.to) {
            continue;
        }
        // The word itself plus its neighbours: "status code", "code review".
        let before: String = text[..m.start()].chars().rev().take_while(|c| !matches!(c, '\n' | '.' | '!' | '?' | ',')).take(16).collect::<Vec<_>>().into_iter().rev().collect();
        let after: String = text[m.end()..].chars().take(12).take_while(|c| c.is_alphabetic() || matches!(c, ' ' | '-')).collect();
        if !OTHER.is_match(&format!("{before}{}{after}", m.as_str())) {
            out.push(Keyword { from: m.start(), to: m.end(), strong: false });
        }
    }
    out
}

/// Letters and digits touching the match make it part of a longer token.
fn stands_alone(text: &str, from: usize, to: usize) -> bool {
    let joins = |c: Option<char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
    !joins(text[..from].chars().next_back()) && !joins(text[to..].chars().next())
}

fn candidates(text: &str) -> Vec<Candidate> {
    let mut out = vec![];
    for c in PREFIXED.captures_iter(text) {
        let (m, d) = (c.get(0).unwrap(), &c[1]);
        out.push(Candidate { code: d.into(), from: m.start(), to: m.end(), odd: 0, shy: false });
    }
    let taken = |out: &[Candidate], a: usize, b: usize| out.iter().any(|c| c.from < b && a < c.to);
    for m in DIGITS.find_iter(text) {
        if taken(&out, m.start(), m.end()) || !stands_alone(text, m.start(), m.end()) || text[..m.start()].ends_with('+') {
            continue;
        }
        if let Some((code, a, b, odd, shy)) = digits(m.as_str()) {
            out.push(Candidate { code, from: m.start() + a, to: m.start() + b, odd, shy });
        }
    }
    for m in ALNUM.find_iter(text) {
        let s = m.as_str();
        let (n, digits) = (s.len(), s.bytes().filter(u8::is_ascii_digit).count());
        if taken(&out, m.start(), m.end()) || !stands_alone(text, m.start(), m.end()) || digits == n || s.replace('-', "").bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let split = s.contains('-');
        let ok = if split { (7..=9).contains(&n) && s.split('-').all(|p| (3..=4).contains(&p.len())) } else { (4..=10).contains(&n) };
        if ok {
            let shy = digits == 0 || n == 4;
            out.push(Candidate { code: s.into(), from: m.start(), to: m.end(), odd: 10, shy });
        }
    }
    for m in MIXED.find_iter(text) {
        let s = m.as_str();
        let has = |f: fn(&u8) -> bool| s.bytes().any(|b| f(&b));
        if !taken(&out, m.start(), m.end()) && stands_alone(text, m.start(), m.end()) && has(u8::is_ascii_digit) && has(u8::is_ascii_lowercase) {
            out.push(Candidate { code: s.into(), from: m.start(), to: m.end(), odd: 15, shy: true });
        }
    }
    out
}

/// Reads a run of digit groups: the code, its byte range, and how unusual it is.
fn digits(run: &str) -> Option<(String, usize, usize, usize, bool)> {
    let mut groups: Vec<(usize, usize)> = vec![];
    let mut seps = vec![];
    for (i, c) in run.char_indices() {
        if c.is_ascii_digit() {
            match groups.last_mut() {
                Some(g) if g.1 == i => g.1 = i + 1,
                _ => groups.push((i, i + 1)),
            }
        } else {
            seps.push(if c == '–' {
                '-'
            } else if c.is_whitespace() {
                ' '
            } else {
                c
            });
        }
    }
    if seps.is_empty() {
        let n = run.len();
        let date = n == 4 && matches!(run.parse(), Ok(1900..=2099)) || n == 8 && chrono::NaiveDate::parse_from_str(run, "%Y%m%d").is_ok_and(|d| d > chrono::NaiveDate::default());
        return (4..=8).contains(&n).then(|| (run.into(), 0, n, if n == 6 { 0 } else { 4 }, date));
    }
    let len: Vec<usize> = groups.iter().map(|g| g.1 - g.0).collect();
    let same = seps.windows(2).all(|w| w[0] == w[1]) && matches!(seps[0], ' ' | '-');
    let all = || run.chars().filter(char::is_ascii_digit).collect::<String>();
    match len[..] {
        [3, 3] | [4, 4] if same => Some((all(), 0, run.len(), 2, false)),
        [2, 2, 2] | [3, 3, 3] | [2, 2] | [2, 3] | [3, 2] if same && seps[0] == ' ' => Some((all(), 0, run.len(), 12, true)),
        _ if same && seps[0] == ' ' && len.iter().all(|n| *n == 1) && (4..=8).contains(&len.len()) => Some((all(), 0, run.len(), 8, true)),
        // "482913 10 min": the code followed by some other small number.
        _ if seps[0] == ' ' && matches!(len[0], 5..=8) && len[1] <= 2 => Some((run[..groups[0].1].into(), 0, groups[0].1, 6, false)),
        _ => None,
    }
}

/// How a code reads best: "482 913", "4821 9130", "4821".
pub fn pretty(code: &str) -> (&str, &str) {
    let n = code.len();
    if n < 6 || !code.is_ascii() || code.contains('-') {
        return (code, "");
    }
    code.split_at(n / 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Collects every miss of a test before failing.
    #[derive(Default)]
    struct Check(Vec<String>);
    impl Check {
        fn yes(&mut self, title: &str, body: &str, code: &str) {
            let got = find(title, body);
            if got.as_deref() != Some(code) {
                self.0.push(format!("{title} | {body}: {got:?}, not {code}"));
            }
        }
        fn no(&mut self, title: &str, body: &str) {
            if let Some(c) = find(title, body) {
                self.0.push(format!("{title} | {body}: found {c}"));
            }
        }
    }
    impl Drop for Check {
        fn drop(&mut self) {
            if !std::thread::panicking() {
                assert!(self.0.is_empty(), "\n{}", self.0.join("\n"));
            }
        }
    }

    #[test]
    fn shapes() {
        let mut t = Check::default();
        t.yes("Acme", "Your verification code is 482913", "482913");
        t.yes("Acme", "Your verification code is 482 913.", "482913");
        t.yes("Acme", "Your verification code is 482-913", "482913");
        t.yes("Acme", "Your verification code: 4821", "4821");
        t.yes("Acme", "Your verification code: 48219", "48219");
        t.yes("Acme", "Your verification code: 4821937", "4821937");
        t.yes("Acme", "Your verification code: 48219370", "48219370");
        t.yes("Acme", "Your verification code: 4821 9370", "48219370");
        t.yes("Search", "G-482913 is your Search verification code.", "482913");
        t.yes("Social", "FB-48291 is your confirmation code", "48291");
        t.yes("Games", "Your login code is K7RTX", "K7RTX");
        t.yes("Dev", "Enter the device code WDJB-MJHT", "WDJB-MJHT");
        t.yes("Work", "Your confirmation code: 7RX-9QP", "7RX-9QP");
        t.yes("Work", "Your security code is a7Bx92", "a7Bx92");
        t.yes("Bank", "Your code is 4 8 2 9 1 3", "482913");
        t.yes("Bank", "Votre code est 48 29 13", "482913");
        t.yes("Acme", "Your code is \"482913\"", "482913");
        t.yes("Acme", "Your code is (482913)", "482913");
        t.yes("Acme", "Your code: *482913*", "482913");
        t.yes("Acme", "Your verification code is\n\n482913\n\nIt expires in 10 minutes.", "482913");
    }

    #[test]
    fn phrasing() {
        let mut t = Check::default();
        t.yes("Acme", "482913 is your Acme code", "482913");
        t.yes("Acme", "482913 is your one-time password. Do not share it.", "482913");
        t.yes("Acme", "Use 482913 to sign in to Acme.", "482913");
        t.yes("Acme", "Enter 482913 to verify your phone number", "482913");
        t.yes("Acme", "Someone tried to sign in. If this was you, enter 482913 to confirm.", "482913");
        t.yes("Acme", "Your OTP is 482913 and is valid for 10 minutes", "482913");
        t.yes("Acme", "OTP:482913", "482913");
        t.yes("Acme", "<#> Your Acme code is 482913\nFA+9qCX9VSu", "482913");
        t.yes("Acme", "Your code is 482913.\n\n@example.com #482913", "482913");
        t.yes("Your login code", "482913", "482913");
        t.yes("482913 is your Acme code", "Enter it on the sign-in page", "482913");
        t.yes("Verify your email", "482913", "482913");
        t.yes("Acme", "Your code 482913 expires in 10 minutes", "482913");
        t.yes("Acme", "Verification code 482913 10 min left", "482913");
        t.yes("Acme", "PIN: 4821", "4821");
        t.yes("Acme", "Your verification code is 2024", "2024");
        t.yes("Acme", "We received a request to sign in to your account from a new device. Your security code is below.\n482913", "482913");
        t.yes("Acme", "Your Acme code for login is 482913", "482913");
        t.yes("Acme", "To verify your account, use the following passcode: 482913", "482913");
        t.yes("Acme", "Your two-factor code is 482913", "482913");
    }

    #[test]
    fn common_senders() {
        let mut t = Check::default();
        t.yes("Chat", "Your Chat code: 482-913\n\nYou can also tap on this link to verify your phone: v.example.com/482913", "482913");
        t.yes("Photos", "482 913 is your Photos code. Don't share it. #ph", "482913");
        t.yes("Chat", "Login code: 48213. Do not give this code to anyone, even if they say they are from Chat!", "48213");
        t.yes("Games", "Here's the Guard code you need to login to account sam:\nK7RTX", "K7RTX");
        t.yes("Games: Your two-factor sign in code", "482913", "482913");
        t.yes("Your Acme verification code - 482913", "Hi Sam, use the code above.", "482913");
        t.yes("Account security code", "Please use the following security code for your account. Security code: 4821937. If you don't recognise it, ignore this.", "4821937");
        t.yes("Acme", "Your verification code for the account of Sam Smith ending 99 is 482913", "482913");
        t.yes("Acme", "Your code is 482913, expires 12:45", "482913");
        t.yes("Acme", "Your verification code is 0482", "0482");
        t.yes("Bank", "Ihr Einmal-Passwort: 482913", "482913");
        t.yes("Bank", "smsTAN: 482913 für Ihre Zahlung von 1.250,00 EUR an Shop", "482913");
        t.yes("Bank", "Din BankID-kod: 482913", "482913");
        t.yes("Tjänst", "Din kod för inloggning 482913", "482913");
        t.yes("Tjänst", "KOD 4821", "4821");
        t.yes("Server", "Your temporary password is aB3x9Z", "aB3x9Z");
        t.yes("Acme", "ACME: VERIFICATION CODE 482913. MSG&DATA RATES MAY APPLY", "482913");
    }

    #[test]
    fn code_shaped_noise() {
        let mut t = Check::default();
        t.no("Sam", "your code was used 4821 times");
        t.no("Sam", "that code snippet has 4821 chars");
        t.no("Repo", "Fix pin code parser (#4821)");
        t.no("Repo", "Refactor code in module 48213");
        t.no("Bank", "OTP Bank closed at 18450 HUF");
        t.no("Acme", "2FA is now on for 4821 users");
        t.no("Acme", "Enable 2FA before 20261201");
        t.no("Acme", "Security code changed at 14:05 on 12/01/2026");
        t.no("Acme", "Your device serial number is 48219370");
        t.no("Acme", "Social security number 482-91-3000");
        t.no("Agent", "Claude Code used 48213 tokens");
        t.no("Agent", "Codex finished 48213 files");
        t.no("Shop", "Free shipping with code SHIP2026 at checkout");
        t.no("Shop", "Spara 20% med kod VINTER25");
        t.no("Sam", "MEET ME AT PLATFORM 9 AND BRING THE CODE");
        t.no("Sam", "READ THE CODE REVIEW ASAP");
        t.no("Sam", "192.168.10.4821 is not an address, 10.0.0.1 is");
        t.no("News", "Code Red: 48213 evacuated");
        t.no("Pay", "Payment of 482,913.00 confirmed");
        t.no("Mail", "Password reset requested on 1 December 2026");
    }

    #[test]
    fn picks_the_code_among_numbers() {
        let mut t = Check::default();
        t.yes("Bank", "Card ending 4821: use code 730154 to approve 1,299.00 SEK at Shop 2026", "730154");
        t.yes("Bank", "Your OTP for the payment of $1,250.00 on card ****4821 is 730154. Valid until 12:30.", "730154");
        t.yes("Bank", "730154 is your code for a purchase of 2500 kr. Call 0771 123 456 if this was not you.", "730154");
        t.yes("Acme", "Your order 88214 is held. Verification code: 730154", "730154");
        t.yes("Acme", "Login code: 730154. If you did not ask for it, call +1 555 123 4567.", "730154");
        t.yes("Acme", "On 2026-12-01 at 14:05 a login code was requested: 730154", "730154");
        t.yes("Acme", "Your code is 730154. See https://example.com/r/991823?c=112233", "730154");
    }

    #[test]
    fn languages() {
        let mut t = Check::default();
        t.yes("Banken", "Din engångskod är 482913", "482913");
        t.yes("Tjänst", "Din verifieringskod: 482 913. Dela den inte.", "482913");
        t.yes("Tjänst", "482913 är din kod för att logga in", "482913");
        t.yes("Tjänst", "Använd 482913 för att logga in", "482913");
        t.yes("Tjeneste", "Din bekreftelseskode er 482913", "482913");
        t.yes("Tjeneste", "Din engangskode er 482913", "482913");
        t.yes("Dienst", "Ihr Bestätigungscode lautet 482913", "482913");
        t.yes("Dienst", "482913 ist Ihr Code", "482913");
        t.yes("Dienst", "Ihre TAN für die Überweisung: 482913", "482913");
        t.yes("Dienst", "Einmalpasswort: 482913. Gültig für 5 Minuten.", "482913");
        t.yes("Dienst", "Je verificatiecode is 482913", "482913");
        t.yes("Service", "Votre code de vérification est 482913", "482913");
        t.yes("Service", "Votre code Acme est : 482 913", "482913");
        t.yes("Service", "482913 est votre code de connexion", "482913");
        t.yes("Servicio", "Tu código de verificación es 482913", "482913");
        t.yes("Servicio", "Tu código es 482913. No lo compartas.", "482913");
        t.yes("Serviço", "Seu código de segurança é 482913", "482913");
        t.yes("Servizio", "Il tuo codice di verifica è 482913", "482913");
        t.yes("Palvelu", "Vahvistuskoodisi on 482913", "482913");
        t.yes("Usługa", "Twój kod weryfikacyjny to 482913", "482913");
        t.yes("Služba", "Váš ověřovací kód: 482913", "482913");
        t.yes("Hizmet", "Doğrulama kodunuz: 482913", "482913");
        t.yes("Сервис", "Ваш код подтверждения: 482913. Никому не сообщайте", "482913");
        t.yes("Сервис", "482913 — ваш код", "482913");
        t.yes("Сервіс", "Код підтвердження 482913", "482913");
        t.yes("服务", "【服务】您的验证码是482913，5分钟内有效。", "482913");
        t.yes("服務", "驗證碼：482913", "482913");
        t.yes("サービス", "認証コード：482913", "482913");
        t.yes("サービス", "482913 が確認コードです。", "482913");
        t.yes("서비스", "인증번호 [482913]를 입력해주세요", "482913");
        t.yes("خدمة", "رمز التحقق الخاص بك هو 482913", "482913");
        t.yes("שירות", "קוד האימות שלך הוא 482913", "482913");
        t.yes("सेवा", "आपका ओटीपी 482913 है", "482913");
        t.yes("Dịch vụ", "Mã xác nhận của bạn là 482913", "482913");
        t.yes("Layanan", "Kode verifikasi Anda: 482913", "482913");
    }

    #[test]
    fn prices_years_phones_times() {
        let mut t = Check::default();
        t.no("Shop", "Your total is $4821");
        t.no("Shop", "Use code SAVE20 for 20% off, only 1299 kr today");
        t.no("Shop", "Now 1 299 kr");
        t.no("Shop", "Price: 482913 SEK");
        t.no("Bank", "You received 2500 USD");
        t.no("News", "The best films of 2026");
        t.no("News", "Since 1984 this code of conduct has changed little");
        t.no("Sam", "Call me at 555-1234");
        t.no("Sam", "my new number is 070 123 45 67");
        t.no("Sam", "+46 70 123 45 67");
        t.no("Sam", "(555) 123-4567 is the office");
        t.no("Sam", "See you at 12:30");
        t.no("Calendar", "Standup 09:30 - 09:45");
        t.no("Sam", "10-12-2026 works");
        t.no("Sam", "dinner 2025-11-30 19:30?");
        t.no("Support", "We will never ask for your verification code. Call 08123456 with questions");
    }

    #[test]
    fn orders_tracking_and_ids() {
        let mut t = Check::default();
        t.no("Shop", "Order 482913 has shipped");
        t.no("Post", "Your parcel UA123456789SE is on its way");
        t.no("Post", "Tracking number 1Z999AA10123456784");
        t.no("Shop", "Your order #482913 is ready");
        t.no("Repo", "PR #4821: fix status code handling");
        t.no("Repo", "Code review requested on 48210 lines");
        t.no("CI", "Build 48213 failed with exit code 3221225477");
        t.no("CI", "Error code: 50012");
        t.no("Editor", "VS Code 1.96.2 is available");
        t.no("Shop", "Your discount code: 482913");
        t.no("Shop", "Promo code WINTER25 ends tonight");
        t.no("Shop", "Gift card code: AB12CD34");
        t.no("Travel", "Your booking confirmation code is XK4T9Q");
        t.no("Maps", "Zip code 90210");
        t.no("Bank", "Card ending in 4821 was charged");
        t.no("Bank", "Konto 4821 har fått en insättning");
        t.no("Health", "You walked 8214 steps");
        t.no("Steam", "1234 people are playing");
        t.no("Sam", "the source code is 4821 lines");
        t.no("Weather", "1013 hPa, rising");
        t.no("Game", "New record: 48213!");
    }

    #[test]
    fn ordinary_messages() {
        let mut t = Check::default();
        t.no("Sam", "Still on for seven? I booked the table by the window");
        t.no("Mail", "Your train tickets\nUppsala, 4 December, 08:12");
        t.no("Sam", "Sent you the new build");
        t.no("Sam", "PLEASE CALL ME BACK ASAP");
        t.no("Sam", "what's the code?");
        t.no("Acme", "Your code has expired. Request a new one.");
        t.no("Acme", "Your password was changed");
        t.no("Acme", "New sign-in from Windows on 1 December");
        t.no("", "");
        t.no("Sam", "🎉🎉🎉");
        t.no("Sam", &"lorem 4821 ipsum ".repeat(400));
    }

    #[test]
    fn splits_for_reading() {
        assert_eq!(pretty("482913"), ("482", "913"));
        assert_eq!(pretty("48219370"), ("4821", "9370"));
        assert_eq!(pretty("4821"), ("4821", ""));
        assert_eq!(pretty("7RX-9QP"), ("7RX-9QP", ""));
    }
}
