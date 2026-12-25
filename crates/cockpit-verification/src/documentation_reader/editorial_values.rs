fn single_value<'a>(
    values: impl IntoIterator<Item = &'a str>,
    missing: &'static str,
    repeated: &'static str,
) -> Result<&'a str, &'static str> {
    let mut values = values.into_iter();
    let first = values.next().ok_or(missing)?;
    if values.next().is_some() {
        return Err(repeated);
    }
    Ok(first)
}

fn prose_key(value: &str) -> String {
    if value.trim().eq_ignore_ascii_case("null") {
        return String::new();
    }
    value
        .chars()
        .filter(|character| character.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

pub(super) fn check_description<'a>(
    title: &str,
    values: impl IntoIterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let description = single_value(
        values,
        "description is required",
        "description must occur exactly once",
    )?;
    let description = prose_key(description);
    if description.is_empty() {
        return Err("description must contain text");
    }
    if description == prose_key(title) {
        return Err("description must explain the page's purpose, not repeat its title");
    }
    Ok(())
}

pub(super) fn check_author<'a>(
    values: impl IntoIterator<Item = &'a str>,
) -> Result<(), &'static str> {
    let author = single_value(
        values,
        "author is required",
        "author must occur exactly once",
    )?;
    let author = prose_key(author);
    if author.is_empty() {
        return Err("author must contain a name");
    }
    if ["AI Cockpit maintainers", "AI Cockpit 维护者"]
        .iter()
        .any(|placeholder| prose_key(placeholder) == author)
    {
        return Err(
            "author must name the responsible author, not use the old maintainer placeholder",
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_echoes_do_not_become_descriptions_through_formatting() {
        for (title, description) in [
            ("Install AI Cockpit", "'INSTALL–AI cockpit.'"),
            (
                "公開パッケージのインストール",
                "「公開パッケージのインストール」",
            ),
            ("历史 Work Item 恢复", "历史 Work Item 恢复。"),
        ] {
            assert!(
                check_description(title, [description])
                    .unwrap_err()
                    .contains("not repeat its title")
            );
        }
    }

    #[test]
    fn descriptions_have_one_nonempty_value_and_keep_reader_judgment_separate() {
        assert!(check_description("Install", []).is_err());
        assert!(check_description("Install", ["   "]).is_err());
        assert!(check_description("Install", ["''"]).is_err());
        assert!(check_description("Install", ["null"]).is_err());
        assert!(check_description("Install", ["Choose a package", "Verify it"]).is_err());
        for (title, description) in [
            ("Install", "Choose a package and compare its checksum."),
            ("導入", "対象パッケージとチェックサムを照合する。"),
            ("安装", "选择适合平台的安装包并核对校验和。"),
        ] {
            assert_eq!(check_description(title, [description]), Ok(()));
        }
    }

    #[test]
    fn authors_are_unique_named_values_without_a_fixed_person_allowlist() {
        for invalid in [
            "",
            "  ",
            "''",
            "AI Cockpit maintainers",
            "AI Cockpit 维护者",
        ] {
            assert!(check_author([invalid]).is_err());
        }
        assert!(check_author([]).is_err());
        assert!(check_author(["Alice Reviewer", "山田 純"]).is_err());
        for named in ["Alice Reviewer", "山田 純", "李 明", "Ray"] {
            assert_eq!(check_author([named]), Ok(()));
        }
    }
}
