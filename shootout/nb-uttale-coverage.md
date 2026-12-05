# NB Uttale coverage audit

East Norwegian written-style IPA is shown as published. `casefold` indicates a capitalization fallback.
A spelling hit can be a homograph. The judgement column compares the attested reading to eSpeak NG nb.

| Term | Match | NB Uttale IPA | eSpeak nb IPA | Judgement |
| --- | --- | --- | --- | --- |
| Gjensidige | casefold | `"jɛn.ˌsɪː.dɪ.ə` | `jˈɛnsiːdˌiːɡa` | NB omits the medial g; eSpeak says ɡ. |
| Gjensidiges | exact | `"jɛn.ˌsɪː.dɪ.əs`, `jən.'sɪː.dɪ.əs` | `jˈɛnsiːdˌiːɡəs` | Both NB variants omit the medial g; eSpeak says ɡ. |
| Vipps | casefold | `'vɪps` | `vˈɪpːs` | NB has short p; eSpeak gives pː. Both produce the same syllable. |
| Vippsen | missing | — | `vˈɪpːsən` | Inflected form lacks a row. |
| Skatteetaten | casefold | `"skɑ.tə.ə.ˌtɑː.tn̩` | `skˈɑtːeːˌeːtatən` | NB has two schwas and long stressed ɑː; eSpeak lengthens two e vowels. |
| Skatteetatens | casefold | `"skɑ.tə.ə.ˌtɑː.tn̩s` | `skˈɑtːeːˌeːtatəns` | The possessive retains the schwa and stress differences. |
| NAV | casefold | `'nɑːv` | `nˈav` | NB has long back ɑː; eSpeak has short front a. |
| NAVs | casefold | `'nɑːvs` | `nˈɑvs` | NB preserves the long vowel in the possessive; eSpeak shortens it. |
| Elkjøp | exact | `'ɛl.ˌçøːp` | `ˈɛlxøːp` | NB uses ç; eSpeak uses x. |
| Elkjøps | missing | — | `ˈɛlxœps` | Possessive lacks a row. |
| DNB | exact | `ˌdeː.ən.'beː` | `dˌeːˌɛnbˈeː` | NB reduces the middle letter name to ən; eSpeak stresses ɛn. |
| DNBs | casefold | `ˌdeː.ən.'beːs` | `dˌeːˌɛnbˌeːˈɛs` | NB appends s; eSpeak reads a separate stressed ɛs. |
| Altinn | missing | — | `ˈɑltɪn` | Brand name lacks a row. |
| Altinns | missing | — | `ˈɑltɪns` | Possessive lacks a row. |
| BankID | missing | — | `bˈɑŋk ˈiːd` | Brand name lacks a row. |
| BankID-en | missing | — | `bˈɑŋk ˌiːdˈeːeːn` | Hyphenated inflection lacks a row. |
| Brukskonto | casefold | `'brʉːk.ˌskɔn.tʊ` | `brˈʉkskɔntˌuː` | NB has long ʉː and short final ʊ; eSpeak ends in long uː. |
| Brukskontoen | missing | — | `brˈʉkskɔntˌɔan` | Definite form lacks a row. |
| Tromsø | exact | `"trʊm.ˌsøː` | `trˈɔmsøː` | NB uses ʊ in the first syllable; eSpeak uses ɔ. |
| Tromsøs | missing | — | `trˈɔmsøːs` | Place-name possessive lacks a row. |
| Ruter | casefold | `"rʉː.tər`, `'rʉː.tər` | `rˈʉːtər` | Segmental reading is close; the lowercase noun and verb rows have two tonemes and no operator tag. |
| Ruters | casefold | `"rʉː.təʂ` | `rˈʉːtaʃ` | NB uses retroflex ʂ; eSpeak uses ʃ. Lowercase noun row. |
| Vy | casefold | `'vyː` | `vˈyː` | Both use long yː; the NB hit is a lowercase noun homograph. |
| Vys | casefold | `'vyːs` | `vˈyːs` | Both use long yː and s; the NB hit is a lowercase noun homograph. |
| Posten | casefold | `'pɔ.stn̩` | `pˈʊstən` | NB has open ɔ and syllabic n; eSpeak has ʊ and ən. |
| Postens | casefold | `'pɔ.stn̩s` | `pˈʊstəns` | NB retains open ɔ and syllabic n in the possessive. |
| Finn | exact | `'fɪn` | `fˈɪn` | Both use ɪ; the exact NB row is tagged as a personal name. |
| Finn.no | missing | — | `fˈɪn pˈʉŋktʉːm nˈuː` | Dotted brand lacks a row; the engine has a separate domain rule. |
| OBOS | exact | `'uː.bʊs`, `ʊ.'buːs` | `ˈuːbuːs` | Exact proper-name entry ends in short ʊ; eSpeak lengthens uː. Lowercase obos has a distinct reading. |
| OBOS' | missing | — | `ˈuːbuːs` | Spelling with the final apostrophe lacks a row. |
| Storebrand | exact | `"stuː.rə.ˌbrɑn` | `stˈuːrəbrˌɑnn` | Vowels agree; eSpeak shows a longer final n sequence than NB. |
| Storebrands | missing | — | `stˈuːrəbrˌɑnns` | Possessive lacks a row. |
| Fremtind | missing | — | `frˈɛmtɪnn` | Brand name lacks a row. |
| Fremtinds | missing | — | `frˈɛmtɪnns` | Possessive lacks a row. |
| Helsenorge | missing | — | `hˈɛlseːnˌɔrɡa` | Service name lacks a row. |
| Helsenorges | missing | — | `hˈɛlseːnˌɔrɡəs` | Possessive lacks a row. |
| Lånekassen | exact | `"loː.nə.ˌkɑ.sn̩` | `lˈoːneːkˌɑssən` | NB uses medial schwa and syllabic n; eSpeak uses eː and ən. |
| Lånekassens | exact | `"loː.nə.ˌkɑ.sn̩s` | `lˈoːneːkˌɑssəns` | The possessive preserves the reduced medial vowel and syllabic ending. |
| Husbanken | exact | `"hʉːs.bɑŋ.kən`, `"hʉːs.ˌbɑŋ.kən` | `hˈʉsbɑŋkən` | NB lengthens ʉː and provides two secondary-stress variants. |
| Husbankens | casefold | `"hʉːs.ˌbɑŋ.kəns` | `hˈʉsbɑŋkəns` | NB preserves long ʉː and secondary compound stress. |
| kommune | exact | `kʊ."mʉː.nə` | `kˈɔmmʉːna` | NB stresses the second syllable, with initial ʊ and final ə; eSpeak stresses kɔ and ends in a. |
| kommunen | exact | `kʊ."mʉː.nn̩` | `kˈɔmmʉːnən` | NB stresses the second syllable and uses a syllabic final n. |
| kommunens | exact | `kʊ."mʉː.nn̩s` | `kˈɔmmʉːnəns` | NB stresses the second syllable and preserves the syllabic n in the possessive. |
| fastlege | exact | `'fɑ.ˌstleː.gə` | `fˈɑstleːɡa` | NB ends in schwa; eSpeak ends in a. |
| fastlegen | exact | `'fɑ.ˌstleː.gən` | `fˈɑstleːɡən` | Vowels agree; NB marks secondary stress in the second compound member. |
| fastlegens | exact | `'fɑ.ˌstleː.gəns` | `fˈɑstleːɡəns` | Vowels agree; NB keeps secondary stress in the possessive. |
| egenmelding | exact | `"eː.gən.ˌmɛ.lɪŋ` | `ˈeːɡənmˌɛllɪŋ` | Both preserve the vowels; eSpeak doubles l and NB has one l. |
| egenmeldingen | exact | `"eː.gən.ˌmɛ.lɪŋ.ən` | `ˈeːɡənmˌɛllɪŋən` | Both preserve the vowels; eSpeak doubles l in the definite form. |
| dekkhotell | missing | — | `dˈɛkːhuːtˌɛl` | Compound lacks a row. |
| dekkhotellet | missing | — | `dˈɛkːhuːtˌɛllət` | Definite compound lacks a row. |
| trafikkforsikringsavgift | missing | — | `trˈafɪkːfˌɔrʃɪkrˌɪŋsɑvjˌɪft` | Compound lacks a row. |
| trafikkforsikringsavgiften | missing | — | `trˈafɪkːfˌɔrʃɪkrˌɪŋsɑvjˌɪftən` | Definite compound lacks a row. |
| forsikringsselskap | exact | `fɔ.'ʂɪ.krɪŋs.səl.ˌskɑːp` | `fˈɔrʃɪkrˌɪŋssəlskˌap` | NB stresses ʂɪ and lengthens ɑː in skap; eSpeak stresses the first vowel and uses short a. |
| forsikringsselskapet | exact | `fɔ.'ʂɪ.krɪŋs.səl.ˌskɑː.pə` | `fˈɔrʃɪkrˌɪŋssəlskˌapət` | NB keeps the stress placement, long ɑː and unstressed ending; eSpeak pronounces a final t. |
| reiseforsikring | exact | `"ræ͡ɪ.sə.fɔ.ˌʂɪ.krɪŋ` | `rˈaɪseːfˌɔrʃɪkrˌɪŋ` | NB uses æɪ and schwa in reise; eSpeak uses aɪ and long eː. |
| reiseforsikringen | exact | `"ræ͡ɪ.sə.fɔ.ˌʂɪ.krɪŋ.ən` | `rˈaɪseːfˌɔrʃɪkrˌɪŋən` | The definite form keeps the diphthong and schwa differences. |
| skattemelding | exact | `"skɑ.tə.ˌmɛ.lɪŋ` | `skˈɑtːeːmˌɛllɪŋ` | NB reduces medial e to schwa; eSpeak uses eː. |
| skattemeldingen | exact | `"skɑ.tə.ˌmɛ.lɪŋ.ən` | `skˈɑtːeːmˌɛllɪŋən` | NB keeps the schwa in the definite form. |
| arbeidsavtale | exact | `"ɑr.bæ͡ɪd.sɑːv.ˌtɑː.lə` | `ˈɑrbaɪdsˌɑvtala` | NB uses æɪ, long ɑː in avtale and final ə; eSpeak uses aɪ and final a. |
| arbeidsavtalen | exact | `"ɑr.bæ͡ɪd.sɑːv.ˌtɑː.ln̩` | `ˈɑrbaɪdsˌɑvtalən` | NB uses æɪ, long ɑː and syllabic n in the definite form. |
| barnehage | exact | `"bɑː.ɳə.ˌhɑː.gə` | `bˈɑrneːhˌaɡa` | NB uses retroflex ɳ, short schwa and long ɑː; eSpeak separates rn and uses eː. |
| barnehagen | exact | `"bɑ.ɳə.ˌhɑː.gən`, `"bɑː.ɳə.ˌhɑː.gən` | `bˈɑrneːhˌaɡən` | NB keeps ɳ, medial schwa and long ɑː with two initial vowel lengths. |
| sykmelding | exact | `"syːk.ˌmɛ.lɪŋ` | `sˈykməllˌɪŋ` | NB keeps long yː and stressed ɛ in melding; eSpeak uses short y and ə. |
| sykmeldingen | exact | `"syːk.ˌmɛ.lɪŋ.ən` | `sˈykməllˌɪŋən` | The definite NB form keeps long yː and stressed ɛ. |
| sparekonto | exact | `"spɑː.rə.ˌkɔn.tʊ` | `spˈareːkˌɔntuː` | NB uses long ɑː, schwa and short final ʊ; eSpeak lengthens the medial and final vowels. |
| sparekontoen | exact | `"spɑː.rə.ˌkɔn.tʊ.ən` | `spˈareːkˌɔntɔan` | NB preserves the vowel qualities and ends in ʊən; eSpeak ends in ɔan. |
