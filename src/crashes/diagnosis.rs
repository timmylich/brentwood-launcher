#[derive(Default)]
pub(super) struct Facts {
    pub code: Option<u32>,
    pub window: Option<bool>,
    pub other: bool,
    pub modlog: String,
    pub dump: String,
    pub fault: String,
    pub owners: Vec<(String, String, String)>,
    pub missing_vc: bool,
    pub missing_dx: bool,
    pub low: bool,
    pub unwritable: bool,
    pub damaged: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum Fix {
    Graphics,
    Disable(String),
}

#[derive(Debug)]
pub struct Diagnosis {
    pub problem: String,
    pub advice: String,
    pub fix: Option<Fix>,
}

impl Diagnosis {
    pub fn message(&self) -> String {
        format!("{}. {}", self.problem, self.advice)
    }
}

fn named(line: &str) -> Option<&str> {
    let (_, module) = line.split_once(" in ")?;
    let name = module
        .split(" (+")
        .next()?
        .trim()
        .rsplit(['\\', '/'])
        .next()?;
    (name.len() <= 128 && name.to_ascii_lowercase().ends_with(".asi")).then_some(name)
}

pub(super) fn diagnose(f: &Facts) -> Diagnosis {
    let plain = |problem: &str, advice: &str| Diagnosis {
        problem: problem.into(),
        advice: advice.into(),
        fix: None,
    };
    let logs = format!("{}\n{}", f.modlog, f.dump);
    let exception = |line: &str| line.to_ascii_lowercase().contains("unhandled exception");
    let culprit = logs.lines().filter(|l| exception(l)).find_map(named);
    let duplicate = logs.lines().any(|l| {
        let l = l.to_ascii_lowercase();
        l.contains("00746929") && (l.contains("gta_sa.exe") || l.contains("crash address"))
    }) || (f.fault.to_ascii_lowercase().starts_with("gta_sa.exe ")
        && f.fault.split_once(" +").is_some_and(|(_, offset)| {
            u64::from_str_radix(offset.trim_start_matches("0x"), 16) == Ok(0x346929)
        }));
    if f.other || duplicate {
        return plain("Запущена другая GTA SA", "Закройте её и повторите запуск");
    }
    let fault_mod = f
        .fault
        .split(" +")
        .next()
        .filter(|s| s.to_ascii_lowercase().ends_with(".asi"));
    let graphics = f.window == Some(false)
        && !f.modlog.lines().any(exception)
        && f.modlog
            .to_ascii_lowercase()
            .rsplit_once(r#"opening file for streaming "models\gta3.img""#)
            .is_some_and(|(_, tail)| !tail.contains("loading default"));
    if let Some(name) = culprit.or(fault_mod).filter(|_| !graphics) {
        let problem = format!("Сбой в {name}");
        if let Some((_, id, title)) = f
            .owners
            .iter()
            .find(|(file, _, _)| file.eq_ignore_ascii_case(name))
        {
            return Diagnosis {
                problem,
                advice: format!("Отключите «{title}»"),
                fix: Some(Fix::Disable(id.clone())),
            };
        }
        return plain(&problem, "Отключите этот мод или верните исходный файл");
    }
    if matches!(f.code, Some(0xC0000017 | 0xC000012D)) {
        return plain(
            "Не хватило памяти",
            "Закройте лишние программы и включите файл подкачки",
        );
    }
    if f.unwritable {
        return plain(
            "Нет записи в папку игры",
            "Разрешите запись или выберите доступную папку",
        );
    }
    let dll = matches!(
        f.code,
        Some(0xC0000135 | 0xC0000139 | 0xC0000142 | 0xC000007B | 0xC000007A | 0xC0150002)
    );
    if graphics && !dll {
        return Diagnosis {
            problem: "Не запустилась графика".into(),
            advice: "Проверьте драйвер видеокарты и DirectX 9. Запустите игру локально".into(),
            fix: Some(Fix::Graphics),
        };
    }
    if f.missing_vc || f.missing_dx {
        let mut items = vec![];
        if f.missing_vc {
            items.push("Visual C++ 2015–2022 x86");
        }
        if f.missing_dx {
            items.push("DirectX June 2010 (d3dx9_43.dll)");
        }
        return plain(
            "Не найдены библиотеки x86",
            &format!("Установите {}", items.join(" и ")),
        );
    }
    if let Some(name) = f.damaged.first() {
        return plain(
            &format!("Отсутствует или изменён {name}"),
            "Восстановите файл из исходной сборки",
        );
    }
    if dll {
        return plain(
            "Не загрузилась библиотека",
            "Проверьте DLL игры, Visual C++ x86 и DirectX 9",
        );
    }
    if f.low {
        return plain(
            "Мало свободной памяти",
            "Закройте лишние программы и проверьте файл подкачки",
        );
    }
    plain(
        "Причина сбоя неизвестна",
        "Откройте «Настройки → Сбои игры»",
    )
}

#[test]
fn signatures() {
    let mut f = Facts {
        code: Some(0xC0000005),
        window: Some(false),
        modlog: r#"Loading default
Opening file for streaming "MODELS\GTA3.IMG""#
            .into(),
        dump: "assert d3dhook::originalD3DDevice9".into(),
        ..Default::default()
    };
    assert_eq!(diagnose(&f).fix, Some(Fix::Graphics));
    f.dump = "Unhandled exception at 0x123 in Detaching.asi (+0x4)".into();
    assert_eq!(diagnose(&f).fix, Some(Fix::Graphics));
    f.dump.clear();
    f.window = Some(true);
    assert!(diagnose(&f).fix.is_none());
    f.window = Some(false);
    f.modlog.push_str("\nLoading default");
    assert!(diagnose(&f).problem.contains("неизвестна"));
    f.modlog = f.modlog.replace("Loading default", "");
    f.modlog
        .push_str("\nUnhandled exception at 0x123 in X.asi (+0x44)");
    assert!(diagnose(&f).problem.contains("X.asi"));
    f.owners.push(("x.ASI".into(), "x".into(), "Test".into()));
    assert_eq!(diagnose(&f).fix, Some(Fix::Disable("x".into())));
    f.dump = "Unhandled exception at 0x00746929 in gta_sa.exe".into();
    assert!(diagnose(&f).problem.contains("другая"));
    for (facts, word) in [
        (
            Facts {
                other: true,
                ..Default::default()
            },
            "другая",
        ),
        (
            Facts {
                missing_dx: true,
                ..Default::default()
            },
            "d3dx9_43",
        ),
        (
            Facts {
                missing_vc: true,
                ..Default::default()
            },
            "Visual",
        ),
        (
            Facts {
                code: Some(0xc0000135),
                ..Default::default()
            },
            "библиотека",
        ),
        (
            Facts {
                low: true,
                ..Default::default()
            },
            "памяти",
        ),
        (
            Facts {
                unwritable: true,
                ..Default::default()
            },
            "записи",
        ),
        (
            Facts {
                damaged: vec!["samp.dll".into()],
                ..Default::default()
            },
            "samp.dll",
        ),
    ] {
        assert!(diagnose(&facts).message().contains(word));
    }
}
