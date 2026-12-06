use anyhow::{Context, Result, ensure};
use caseless::Caseless;
use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};
use std::{cmp::Ordering, fs::File, io::Read, path::Path};

const MAX_TEXT_BYTES: u64 = 32 * 1024 * 1024;
const MIN_PART: usize = 3;
const MAX_COMPOUND_CHARS: usize = 64;

#[derive(Default)]
pub(crate) struct NbUttale {
    text: String,
    offsets: Vec<u32>,
}

pub(crate) struct Compound<'a> {
    pub(crate) phones: String,
    pub(crate) parts: Vec<&'a str>,
    pub(crate) has_linker: bool,
}

#[derive(Clone, Copy)]
struct Split<'a> {
    count: usize,
    end: usize,
    next: usize,
    phones: &'a str,
}

impl NbUttale {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let file = File::open(path).with_context(|| format!("open NB Uttale map {path:?}"))?;
        Self::decode(file).with_context(|| format!("read NB Uttale map {path:?}"))
    }

    pub(crate) fn load_pinned(path: &Path) -> Result<Self> {
        let pin: serde_json::Value = serde_json::from_str(include_str!("../../../models.json"))
            .expect("valid model manifest");
        let release = &pin["nb_uttale"]["release"];
        let size = release["bytes"].as_u64().expect("NB Uttale asset size");
        let sha256 = release["sha256"].as_str().expect("NB Uttale asset hash");
        let file = File::open(path).with_context(|| format!("open NB Uttale map {path:?}"))?;
        let mut bytes = Vec::with_capacity(size as usize);
        file.take(size + 1)
            .read_to_end(&mut bytes)
            .with_context(|| format!("read NB Uttale map {path:?}"))?;
        ensure!(
            bytes.len() as u64 == size && format!("{:x}", Sha256::digest(&bytes)) == sha256,
            "NB Uttale map {path:?} failed size or SHA-256 verification"
        );
        Self::decode(bytes.as_slice()).with_context(|| format!("read NB Uttale map {path:?}"))
    }

    fn decode(reader: impl Read) -> Result<Self> {
        let mut text = String::new();
        GzDecoder::new(reader)
            .take(MAX_TEXT_BYTES + 1)
            .read_to_string(&mut text)
            .context("decompress NB Uttale map")?;
        ensure!(
            text.len() as u64 <= MAX_TEXT_BYTES,
            "NB Uttale map is too large"
        );
        Self::from_text(text).context("index NB Uttale map")
    }

    pub(crate) fn from_text(mut text: String) -> Result<Self> {
        ensure!(
            !text.is_empty() && text.ends_with('\n'),
            "incomplete NB Uttale map"
        );
        let mut offsets = Vec::new();
        let mut offset = 0;
        let mut previous: Option<&str> = None;
        for record in text.split_terminator('\n') {
            let (spelling, variants) = record.split_once('\t').context("missing TSV separator")?;
            ensure!(
                !spelling.is_empty()
                    && !variants.contains('\t')
                    && variants.split('|').all(|v| !v.is_empty()),
                "invalid NB Uttale row"
            );
            if let Some(previous) = previous {
                let order = compare_folded(previous, spelling).then_with(|| previous.cmp(spelling));
                ensure!(
                    order == Ordering::Less,
                    "unsorted or duplicate NB Uttale spelling"
                );
            }
            offsets.push(offset);
            offset += (record.len() + 1) as u32;
            previous = Some(spelling);
        }
        offsets.push(offset);
        offsets.shrink_to_fit();
        text.shrink_to_fit();
        Ok(Self { text, offsets })
    }

    #[cfg(test)]
    pub(crate) fn allocated_bytes(&self) -> usize {
        self.text.capacity() + self.offsets.capacity() * size_of::<u32>()
    }

    pub(crate) fn is_available(&self) -> bool {
        !self.offsets.is_empty()
    }

    fn row(&self, index: usize) -> (&str, &str) {
        let start = self.offsets[index] as usize;
        let end = self.offsets[index + 1] as usize - 1;
        self.text[start..end].split_once('\t').unwrap()
    }

    /// Returns the selected reading and whether the spelling matched exactly.
    pub(crate) fn lookup(&self, word: &str) -> Option<(&str, bool)> {
        self.lookup_folded(word, &caseless::default_case_fold_str(word))
    }

    pub(crate) fn lookup_folded(&self, word: &str, folded: &str) -> Option<(&str, bool)> {
        let (variants, exact) = self.lookup_variants(word, folded)?;
        Some((variants.split('|').next().unwrap(), exact))
    }

    pub(crate) fn stressed_variant(&self, word: &str) -> Option<&str> {
        let (variants, _) = self.lookup_variants(word, &caseless::default_case_fold_str(word))?;
        variants.split('|').find(|variant| variant.contains('ˈ'))
    }

    fn lookup_variants(&self, word: &str, folded: &str) -> Option<(&str, bool)> {
        let mut lo = 0;
        let mut hi = self.offsets.len().saturating_sub(1);
        let len = hi;
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            if compare_folded(self.row(mid).0, folded) == Ordering::Less {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        let mut first = None;
        for index in lo..len {
            let (spelling, variants) = self.row(index);
            if compare_folded(spelling, folded) != Ordering::Equal {
                break;
            }
            if spelling == word {
                return Some((variants, true));
            }
            first.get_or_insert((variants, false));
        }
        first
    }

    pub(crate) fn compound<'a>(&self, word: &'a str) -> Option<Compound<'a>> {
        if self.offsets.is_empty() || !word.chars().all(char::is_alphabetic) {
            return None;
        }
        let chars = word.chars().count();
        if !(MIN_PART * 2..=MAX_COMPOUND_CHARS).contains(&chars) {
            return None;
        }
        let mut starts: Vec<_> = word.char_indices().map(|(index, _)| index).collect();
        starts.push(word.len());

        // Work backwards so every candidate suffix is considered just once. Retain
        // the longest prefix on ties and prefer a direct boundary to a linking letter.
        let mut best = vec![None; chars + 1];
        best[chars] = Some(Split {
            count: 0,
            end: chars,
            next: chars,
            phones: "",
        });
        for start in (0..=chars - MIN_PART).rev() {
            let longest = if start == 0 { chars - MIN_PART } else { chars };
            for end in (start + MIN_PART..=longest).rev() {
                let linker = word[starts[end]..].starts_with(['s', 'S', 'e', 'E']);
                let tail = best[end]
                    .map(|split| (end, split.count))
                    .into_iter()
                    .chain(
                        (linker && end + 1 < chars)
                            .then(|| best[end + 1].map(|split| (end + 1, split.count)))
                            .flatten(),
                    )
                    .min_by_key(|(_, count)| *count);
                let Some((next, tail_count)) = tail else {
                    continue;
                };
                let count = 1 + tail_count;
                if best[start].is_some_and(|split| split.count <= count) {
                    continue;
                }
                if let Some((phones, _)) = self.lookup(&word[starts[start]..starts[end]]) {
                    best[start] = Some(Split {
                        count,
                        end,
                        next,
                        phones,
                    });
                    if count <= if start == 0 { 2 } else { 1 } {
                        break;
                    }
                }
            }
        }
        let mut split = best[0]?;
        let mut compound = Compound {
            phones: split.phones.to_owned(),
            parts: vec![&word[..starts[split.end]]],
            has_linker: false,
        };
        while split.next < chars {
            let link = &word[starts[split.end]..starts[split.next]];
            compound.has_linker |= !link.is_empty();
            compound.phones.push_str(match link {
                "s" | "S" => "s",
                "e" | "E" => "ə",
                _ => "",
            });
            let start = split.next;
            split = best[start].unwrap();
            compound.parts.push(&word[starts[start]..starts[split.end]]);
            let mut primary_seen = false;
            for phone in split.phones.chars() {
                match phone {
                    'ˈ' if !primary_seen => {
                        compound.phones.push('ˌ');
                        primary_seen = true;
                    }
                    'ˈ' | 'ˌ' => {}
                    phone => compound.phones.push(phone),
                }
            }
        }
        Some(compound)
    }
}

fn compare_folded(left: &str, right: &str) -> Ordering {
    for (index, (a, b)) in left.bytes().zip(right.bytes()).enumerate() {
        // The prefix scanned so far is ASCII, so both slices start at a character boundary.
        if !(a | b).is_ascii() {
            return left[index..]
                .chars()
                .default_case_fold()
                .cmp(right[index..].chars().default_case_fold());
        }
        let order = a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase());
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_exact_then_folded_spelling_and_keeps_alternates() {
        let lexicon =
            NbUttale::from_text("Obos\tˈuːbʊs|ʊˈbuːs\nobos\tɔˈbɔs\nStraße\tˈstrɑːsə\n".into())
                .unwrap();
        assert_eq!(lexicon.lookup("obos").unwrap(), ("ɔˈbɔs", true));
        assert_eq!(lexicon.lookup("OBOS").unwrap(), ("ˈuːbʊs", false));
        assert_eq!(lexicon.lookup("STRASSE").unwrap(), ("ˈstrɑːsə", false));
        assert_eq!(lexicon.row(0).1, "ˈuːbʊs|ʊˈbuːs");
        assert_eq!(lexicon.lookup("missing"), None);
    }

    #[test]
    fn splits_on_known_parts_with_linking_s_and_e_with_secondary_stress() {
        let lexicon = NbUttale::from_text(
            concat!(
                "barn\tˈbɑːɳ\n",
                "hage\tˈhɑːɡə\n",
                "land\tˈlɑn\n",
                "skatt\tˈskɑt\n",
                "sone\tˈsuːnə\n"
            )
            .into(),
        )
        .unwrap();
        assert_eq!(
            lexicon
                .compound("landshage")
                .as_ref()
                .map(|split| split.phones.as_str()),
            Some("ˈlɑnsˌhɑːɡə")
        );
        assert_eq!(
            lexicon
                .compound("barnehage")
                .as_ref()
                .map(|split| split.phones.as_str()),
            Some("ˈbɑːɳəˌhɑːɡə")
        );
        assert_eq!(
            lexicon
                .compound("skattsone")
                .as_ref()
                .map(|split| split.phones.as_str()),
            Some("ˈskɑtˌsuːnə")
        );
        assert!(lexicon.compound("barnes").is_none());
    }

    #[test]
    fn prefers_fewer_parts_and_then_the_longest_first_part() {
        let lexicon = NbUttale::from_text(
            concat!(
                "ball\tˈbɑl\n",
                "ballspill\tˈbɑlˌspɪl\n",
                "bord\tˈbuːr\n",
                "spill\tˈspɪl\n",
                "spillbord\tˈspɪlˌbuːr\n"
            )
            .into(),
        )
        .unwrap();
        assert_eq!(
            lexicon
                .compound("ballspillbord")
                .as_ref()
                .map(|split| split.phones.as_str()),
            Some("ˈbɑlˌspɪlˌbuːr")
        );
        assert!(NbUttale::from_text("b\tˈb\na\tˈɑ\n".into()).is_err());
        assert!(NbUttale::from_text("b\t\n".into()).is_err());
    }
}
