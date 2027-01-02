//! Single source of truth for keyboard shortcuts, keycap labels, and F1/tray help text.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PageKind {
    Select,
    Edit,
    Pair,
    Inspect,
    Ocr,
    Note,
    Callout,
    Pin,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HelpEntry {
    pub page: PageKind,
    pub keycap: &'static str,
    pub desc: &'static str,
}

pub const HELP_ENTRIES: &[HelpEntry] = &[
    // Select
    HelpEntry {
        page: PageKind::Select,
        keycap: "Tab / 1~4",
        desc: "편집 · 복사 · 글자 · 고정 즉시 전환",
    },
    HelpEntry {
        page: PageKind::Select,
        keycap: "W",
        desc: "창·UIA 요소 스냅 순환 (끔 · 창 · 요소)",
    },
    HelpEntry {
        page: PageKind::Select,
        keycap: "Space / Shift",
        desc: "드래그 중 위치 이동 · 정사각형 고정",
    },
    HelpEntry {
        page: PageKind::Select,
        keycap: "L / C",
        desc: "11×11 확대경 · 포인터 HEX 복사 (Shift 유지)",
    },
    HelpEntry {
        page: PageKind::Select,
        keycap: "G / Q / M",
        desc: "같은 위치 · A와 같은 크기 · 다른 모니터 전환",
    },
    HelpEntry {
        page: PageKind::Select,
        keycap: "방향키",
        desc: "1px 미세 이동 (Shift 10px)",
    },
    // Edit
    HelpEntry {
        page: PageKind::Edit,
        keycap: "E / ^D",
        desc: "표시 선택·크기조절·재편집 · 복제 · 삭제(Del)",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "A / B / H / R",
        desc: "화살표 · 강조 · 형광펜 · 불투명 가림",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "N / K / G / X",
        desc: "순번 · 말풍선 · 픽셀 측정 · 다시 자르기",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "V / W / C",
        desc: "잉크 색 · 선 굵기 · HEX 복사(계속 편집)",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "휠 / 0 / 중클릭",
        desc: "2~8배 확대 · 전체 보기 · 화면 이동",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "Z / Y / M",
        desc: "되돌리기 · 다시 실행 · 메모 입력",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "Enter / S / P",
        desc: "복사 · PNG 저장 (Shift 유지) · 화면 고정",
    },
    HelpEntry {
        page: PageKind::Edit,
        keycap: "T / F / ^V",
        desc: "글자 읽기 · B 참고 선택 · 클립보드 B",
    },
    // OCR
    HelpEntry {
        page: PageKind::Ocr,
        keycap: "Ctrl+1~5",
        desc: "원문 · 한 줄 · TSV · Markdown · 코드 블록",
    },
    HelpEntry {
        page: PageKind::Ocr,
        keycap: "^B / ^L",
        desc: "작은 글씨 2× 확대 인식 · 언어 순환",
    },
    HelpEntry {
        page: PageKind::Ocr,
        keycap: "Ctrl+↵ / ^A",
        desc: "글자 복사 · 전체 선택 (Ctrl+C 안전 복사)",
    },
    // Note & Callout
    HelpEntry {
        page: PageKind::Note,
        keycap: "Ctrl+↵ / Esc",
        desc: "하단 메모 적용 · 취소하고 돌아가기",
    },
    HelpEntry {
        page: PageKind::Callout,
        keycap: "Enter / Esc",
        desc: "말풍선 즉시 배치 · 취소하고 돌아가기",
    },
    // Pair
    HelpEntry {
        page: PageKind::Pair,
        keycap: "1~5 / L",
        desc: "요청 프리셋 · 자동/가로/세로 배치 전환",
    },
    HelpEntry {
        page: PageKind::Pair,
        keycap: "A / B / X",
        desc: "A·B 바로 편집 · A↔B 순서 바꾸기",
    },
    HelpEntry {
        page: PageKind::Pair,
        keycap: "T / D / M / ^⇧E",
        desc: "요청 문장 복사 · 정밀 대조 · 하단 메모 · idk 클립",
    },
    // Inspect
    HelpEntry {
        page: PageKind::Inspect,
        keycap: "V / O / F / D",
        desc: "분할 · 겹쳐 보기 · 번갈아 · 차이 강조",
    },
    HelpEntry {
        page: PageKind::Inspect,
        keycap: "Space / H",
        desc: "차이·번갈아 전환 · 세로/가로 분할 축",
    },
    HelpEntry {
        page: PageKind::Inspect,
        keycap: "Tab / C / P / ^⇧E",
        desc: "변경 영역 이동 · 공통 영역 · 고정 · idk 클립",
    },
    HelpEntry {
        page: PageKind::Inspect,
        keycap: "G / Shift+C",
        desc: "자동 맞춤(±32px) · Alt+방향키 · 차이 요약 복사",
    },
    HelpEntry {
        page: PageKind::Inspect,
        keycap: "← → / Home·End",
        desc: "분할선·투명도 조절 (Shift 빠르게)",
    },
    // Pin
    HelpEntry {
        page: PageKind::Pin,
        keycap: "휠 / Ctrl+휠",
        desc: "확대·축소 · 투명도 (더블클릭 접기 · 우클릭 메뉴)",
    },
    HelpEntry {
        page: PageKind::Pin,
        keycap: "^C / C / ^S",
        desc: "원본 이미지 복사 · HEX 복사 · PNG 저장",
    },
    HelpEntry {
        page: PageKind::Pin,
        keycap: "방향키 / 1 / ±",
        desc: "1px 이동(Shift 10px) · 100% 복원 · 확대·축소",
    },
    HelpEntry {
        page: PageKind::Pin,
        keycap: "T / E / F / Esc",
        desc: "글자 읽기 · 다시 편집 · B 대조 · 창 닫기",
    },
];

pub fn entries_for(page: PageKind) -> impl Iterator<Item = &'static HelpEntry> {
    HELP_ENTRIES.iter().filter(move |e| e.page == page)
}

pub fn tray_help_text(version: &str, primary_shortcut: &str) -> String {
    let mut out = format!(
        "ici. Just point.   v{version}\n\n{primary_shortcut}    포인터가 있는 화면에서 선택\n"
    );
    let sections = [
        (PageKind::Select, "[선택]"),
        (PageKind::Edit, "[편집 · 주석]"),
        (PageKind::Ocr, "[글자 읽기]"),
        (PageKind::Pair, "[A·B 전달 카드]"),
        (PageKind::Inspect, "[정밀 대조]"),
        (PageKind::Pin, "[화면 고정(Pin)]"),
    ];
    for (page, heading) in sections {
        out.push('\n');
        out.push_str(heading);
        out.push('\n');
        for e in entries_for(page) {
            out.push_str(&format!("  {}   {}\n", e.keycap, e.desc));
        }
    }
    out.push_str("\nEsc  이전 단계 또는 취소   ·   F1  인라인 단축키 안내\n트레이의 ‘샘플로 연습’은 실제 화면을 읽지 않습니다.");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_main_page_has_non_empty_help_entries_and_tray_summary() {
        for page in [
            PageKind::Select,
            PageKind::Edit,
            PageKind::Ocr,
            PageKind::Pair,
            PageKind::Inspect,
            PageKind::Pin,
        ] {
            let count = entries_for(page).count();
            assert!(count >= 2, "missing help entries for {page:?}");
        }
        let text = tray_help_text("0.3.0", "Ctrl + Alt + I");
        assert!(text.contains("Ctrl + Alt + I"));
        assert!(text.contains("Alt+방향키"));
        assert!(text.contains("Ctrl+1~5"));
        assert!(text.contains("^C / C / ^S"));
    }
}
