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
    fn splits_on_known_parts_with_linking_s_and_e_without_secondary_stress() {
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
        assert_eq!(lexicon.compound("landshage").as_deref(), Some("ˈlɑnshɑːɡə"));
        assert_eq!(
            lexicon.compound("barnehage").as_deref(),
            Some("ˈbɑːɳəhɑːɡə")
        );
        assert_eq!(lexicon.compound("skattsone").as_deref(), Some("ˈskɑtsuːnə"));
        assert_eq!(lexicon.compound("barnes"), None);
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
            lexicon.compound("ballspillbord").as_deref(),
            Some("ˈbɑlˌspɪlbuːr")
        );
        assert!(NbUttale::from_text("b\tˈb\na\tˈɑ\n".into()).is_err());
        assert!(NbUttale::from_text("b\t\n".into()).is_err());
    }
}
