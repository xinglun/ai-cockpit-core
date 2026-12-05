enum Atom {
    Star,
    Any,
    Literal(char),
    Class {
        negated: bool,
        ranges: Vec<(char, char)>,
    },
}

impl Atom {
    fn matches(&self, input: char) -> bool {
        match self {
            Self::Star => false,
            Self::Any => true,
            Self::Literal(character) => *character == input,
            Self::Class { negated, ranges } => {
                *negated
                    != ranges
                        .iter()
                        .any(|(first, last)| *first <= input && input <= *last)
            }
        }
    }
}

pub(super) struct ScopePattern(Vec<Atom>);

impl ScopePattern {
    pub(super) fn parse(pattern: &str) -> Self {
        let input: Vec<char> = pattern.chars().collect();
        let mut atoms = Vec::new();
        let mut cursor = 0;
        while let Some(&character) = input.get(cursor) {
            cursor += 1;
            match character {
                '*' => atoms.push(Atom::Star),
                '?' => atoms.push(Atom::Any),
                '[' => {
                    if let Some((class, consumed)) = character_class(&input[cursor..]) {
                        atoms.push(class);
                        cursor += consumed;
                    } else {
                        atoms.push(Atom::Literal('['));
                    }
                }
                character => atoms.push(Atom::Literal(character)),
            }
        }
        Self(atoms)
    }

    pub(super) fn matches(&self, target: &str) -> bool {
        let target: Vec<char> = target.chars().collect();
        let (mut pattern_index, mut target_index) = (0, 0);
        let mut wildcard = None;
        while let Some(&character) = target.get(target_index) {
            match self.0.get(pattern_index) {
                Some(Atom::Star) => {
                    pattern_index += 1;
                    wildcard = Some((pattern_index, target_index));
                }
                Some(atom) if atom.matches(character) => {
                    pattern_index += 1;
                    target_index += 1;
                }
                _ => {
                    let Some((resume, consumed)) = wildcard else {
                        return false;
                    };
                    pattern_index = resume;
                    target_index = consumed + 1;
                    wildcard = Some((resume, target_index));
                }
            }
        }
        self.0[pattern_index..]
            .iter()
            .all(|atom| matches!(atom, Atom::Star))
    }
}

fn character_class(input: &[char]) -> Option<(Atom, usize)> {
    let mut close = usize::from(input.first() == Some(&'!'));
    close += usize::from(input.get(close) == Some(&']'));
    close += input
        .get(close..)?
        .iter()
        .position(|character| *character == ']')?;
    let body = &input[..close];
    let mut chunks = Vec::<Vec<char>>::new();
    let mut start = 0;
    let mut search = if body.first() == Some(&'!') { 2 } else { 1 };
    while let Some(dash) = body.get(search..).and_then(|rest| {
        rest.iter()
            .position(|character| *character == '-')
            .map(|offset| search + offset)
    }) {
        chunks.push(body[start..dash].to_vec());
        start = dash + 1;
        search = dash + 3;
    }
    if start < body.len() {
        chunks.push(body[start..].to_vec());
    } else if let Some(chunk) = chunks.last_mut() {
        chunk.push('-');
    }
    for index in (1..chunks.len()).rev() {
        if chunks[index - 1]
            .last()
            .zip(chunks[index].first())
            .is_some_and(|(left, right)| left > right)
        {
            let mut right = chunks.remove(index);
            chunks[index - 1].pop();
            chunks[index - 1].extend(right.drain(1..));
        }
    }
    let negated = chunks.first().and_then(|chunk| chunk.first()) == Some(&'!');
    if negated {
        chunks[0].remove(0);
    }
    let mut ranges = Vec::new();
    for (index, chunk) in chunks.iter().enumerate() {
        ranges.extend(chunk.iter().map(|character| (*character, *character)));
        if let Some((&left, &right)) = chunk
            .last()
            .zip(chunks.get(index + 1).and_then(|next| next.first()))
        {
            ranges.push((left, right));
        }
    }
    Some((Atom::Class { negated, ranges }, close + 1))
}
