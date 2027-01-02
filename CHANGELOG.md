# 변경 기록

## 0.4.0 · 2027-01-02

### 교차 프로젝트 계약 · CLI (`ICI2`) · `.idk.clip.json` (#17)

- 순수 Rust·무-의존성 계약 계층 `src/context.rs` (`ici.context.v1`, `ici.diff_spec.v1`, 통일 규격 `idk.clip` v1) 및 FIPS 180-4 SHA-256 · RFC 4648 Base64 인코더를 추가했습니다.
- `Tool::Trim` 이전 동결 마크 배제(`Shot::editable_marks()`), `Tool::Mask` 불투명 박스 전용 직렬화, 마스크와 겹치는 OCR/UIA 자동 제거, `preview_only` 시 `changed_px`/`total_px`/`percent: null` 강제를 적용했습니다.
- `src/launch.rs`에 `--inspect`, `--pair`, `--intent=`, `--diff`, `--auto-align`, `--tol=0|8|24`, `--common-crop` CLI 파서 및 `ICI1` 하위 호환 `ICI2` `WM_COPYDATA` 코덱을 추가하고, `Ctrl + Shift + E` / `클립` 버튼(`.idk.clip.json` 원자적 저장)을 연결했습니다.

### 2단계 Windows UIA 시맨틱 포인팅 · Zero-OCR · 가림 제안 (#18)

- 전용 `TaskKind::Uia` MTA 워커(`IUIAutomation2` 20ms 연결/트랜잭션 타임아웃, `SetAutoSetFocus(false)`)를 구현해 1단계(캡처 병렬, ≤25ms, 메타데이터만)와 2단계(크롭 확정 후 영역 내부만 `Name`/`Value`/`GridItem`) 수집을 분리했습니다. `IsPassword == true` 요소는 절대 값을 읽거나 보관하지 않으며, 전체 스냅샷은 `self.input = None`과 동시에 폐기합니다.
- `W` 키로 `끔 → 창 → UIA 요소` 3단계 스냅(`snap_mode`, 기존 `window_snap` 하위 호환)을 순환하고, `Action::Ocr`에서 무손실 Zero-OCR(`UIA 원본`) 우선 추출 후 WinRT OCR 자동 폴백을 적용했습니다.
- 6종 패턴(비밀번호 입력칸·URL 토큰·API 키/Bearer·이메일·전화/주민번호·Luhn 카드 번호)의 비자동 점선 amber 가림 제안을 추가했습니다(원본 비밀값 미보관, 클릭/`Ctrl + Shift + R` 승인 시에만 불투명 `Tool::Mask` 커밋).

### 인간 주권 `ici-mcp.exe` & Opt-in 온디바이스 AI (#19)

- 순수 Rust MCP 2025-11 코어(`src/mcp.rs`), 기본 OFF(`mcp_enabled = false`) 사용자 SID DACL Named Pipe 서버(`src/desktop/ipc.rs`, `FILE_FLAG_FIRST_PIPE_INSTANCE`, `PIPE_REJECT_REMOTE_CLIENTS`), 별도 콘솔 브리지 `src/bin/ici-mcp.rs`를 추가했습니다.
- 무음 캡처 도구 0건 원칙으로 `Ctrl + Shift + A` 확인 창 기반 1회용 120초 슬롯(`ici.get_published_context` / `ici://published/latest`)과 가시 오버레이+배너 기반 `ici.request_point`(`Esc`/60초 취소 시 0바이트 반환)를 구현했습니다.
- `src/ai.rs` / `src/desktop/ai.rs`에 루프백 전용 `FoundryLocalProvider`, SHA-256 검증 `OrtSidecarProvider`, 안전한 `PhiSilicaProvider` 프로브, `Ctrl + I`(`estimated: true` 배지), 그리고 결정론적 무-AI 코드 블록 들여쓰기 복원(`Ctrl + 5`)을 추가했습니다.

### 수동 스크롤 스티칭 · RAM 전용 APNG 마이크로 루프 · `ici-core` 트레이트 경계 (#20)

- 합성 스크롤 주입 없이 `align.rs` 루마 피라미드를 재사용하는 `src/stitch.rs` (`ScrollStitcher`: 고정 헤더/푸터 감지, 중복/역스크롤 거부, 최저 SAD 심 절단, 최대 `24,000px`/`40M px`)를 추가했습니다.
- 디스크 임시 파일 0개, 96 MiB / 10초 하드 캡 `src/loop_buf.rs` (`LoopBuffer`, 순수 Rust `acTL`/`fcTL`/`fdAT` APNG 인코더, `extract_pair` → `Inspect` 직결, `clear()` 즉시 제로화)를 추가했습니다.
- 크로스플랫폼 셸 분리를 위한 `src/platform.rs` 5대 트레이트(`ScreenCapturer`, `SemanticProvider`, `OcrBackend`, `ClipboardBackend`, `FontRasterizer`)를 정의하고 `v0.4.0` 버전 동기화를 완료했습니다.

## 0.3.0 · 2026-12-30

### 기능 확장 및 워크플로 강화

- **비파괴 주석 완전 편집(`E`)**: 선택한 주석의 끝점·모서리·지시선 핸들 크기 조절, 선택 상태에서 `V`/`W`로 색·굵기 즉시 변경, `Ctrl+D` 복제, 말풍선 더블클릭·`Enter` 원위치 재편집, `HistoryOp::Modify` 완전 Undo/Redo를 추가했습니다. 가림(`R`) 선택 시 가림 배지를 표시하며, `Trim(X)` 이전 표시 클릭 시 안내 토스트를 표시합니다.
- **표현력 강화**: 주변 1px 외곽 중앙값 단색으로 채우는 **배경색 맞춤 가림**(`R` 재입력·`Alt+드래그`, 내부 픽셀 0비트 유지), 바깥을 어둡게 눌러 주는 **스포트라이트 강조**(`B` 재입력·`Alt+드래그`), 대상에서 드래그해 연결하는 **지시선 말풍선**(`K`, `Enter` 즉시 배치, 최대 96자), 대각선 **L자 직교 치수선**·`Alt+클릭` 자동 측정 축 전환(`G`), 메모 최대 500자를 추가했습니다.
- **OCR 워크플로 및 정확도·보안 고도화**: 편집하지 않은 상태에서 언어·2× 전환 시 모달 확인을 생략하고, 원본 2~8배 확대·이동, 단어 클릭(`EM_SETSEL`)·`Ctrl+클릭` 즉시 복사, 드래그 영역 단어 복사·`Shift+드래그` 부분 재인식, 설치된 모든 Windows OCR 언어(`zh-Hans`/`zh-Hant` 구분 + `자동`) 지원, `EM_SETTABSTOPS` TSV 정렬을 추가했습니다. 단일 행 메뉴바 오인식 방지(`rows >= 2`), 수직 겹침 클러스터링 + 1D DP 열 매핑, TSV 제어·제로폭 문자 제거 및 따옴표 수식(`"=..."`) 중화, Markdown `\` 우선 이스케이프, 행 히스테리시스 반전(`enhance`)을 적용했습니다.
- **Pair & Inspect 확장**: `Pair`에서 A/B 클릭 또는 `A`/`B` 키로 개별 화면을 바로 재편집하고, `Intent::Compare` 전용 헤더(`비교 대상`·`비교 기준`)와 3상태 배치(`auto`/`horizontal`/`vertical`)를 지원합니다. `Inspect`에 8×8 타일 BFS 기반 변경 클러스터 감지·`Tab`/`Shift+Tab` 자동 줌 이동, `Shift+C` 정량 수치 요약 복사, `P` 대조 결과 고정, **±32px** 자동 정렬 확장, 크기 불일치 시 명시적 opt-in **공통 영역(좌상단) 대조**(`C`)를 추가했습니다.
- **멀티 모니터 · 입력 경로 · Pin · 설정 확장**: 선택 화면에서 현재 프레임을 즉시 폐기하고 다른 모니터로 전환하는 `M` 키, 이전 모니터를 직접 겨냥하는 `Repeat`, 탐색기 드래그 앤 드롭(`WM_DROPFILES`), CLI 파일 열기(`ici.exe a.png [b.png]`) 및 실행 중 인스턴스 `WM_COPYDATA` 전달(비동기 디코딩)을 추가했습니다. 고정 창(`Pin`)에 썸네일 접힘 바, 트레이 전체 숨기기/보이기, 원위치 재편집 갱신, 참고 화면(B)으로 대조(`F`), 방향키 이동·`1` 100% 복원·`±` 확대를 추가했습니다. `ici.ini`에 사용자 단축키(`hotkey`, `hotkey_repeat`, `hotkey_ocr`), 5종 트레이 프리셋, `window_snap`, `default_quick`, `delay_sec`(비간섭 카운트다운 배지 포함), `color_format`(`hex_upper`/`hex_lower`/`rgb`, `Shift+C` 즉석 `rgb()`)을 추가했습니다.

### 디자인 · HiDPI · 접근성 개선

- `src/theme.rs` 의미론적 디자인 토큰을 도입하고, WCAG AA 대비를 충족하는 잉크 팔레트(`#E03B12` 주황 등, 기존 `#FF4D20` 자동 호환)와 배경 명도별 외곽선/글자 대비(`outline_for`, `text_on`), 색각 이상 친화(CVD-safe) 금색·마젠타 휘도 보존 차이 히트맵을 적용했습니다.
- Edit 툴바에서 색(`V`)·선(`W`)을 하단 1행으로 통합하고 자르기(`X`)를 2행으로 이동해 상단 바를 4버튼으로 간소화했으며, 콘텐츠 기반 가변 버튼 너비로 150~250% DPI와 세로 모니터에서 한글 라벨 잘림을 해소했습니다. 넓은 화면의 세로 OCR은 좌·우 분할 레이아웃을 자동 적용합니다.
- 선택 화면에 상단 클릭 가능 `[1 편집] [2 복사] [3 글자] [4 고정]` 칩, 드래그 전 전체 십자선, 창 스냅/드래그 시각 차별화, 11×11 픽셀 그리드 확대경, 동적 너비 상태 바, `F1` 인라인 도움말을 적용했습니다.
- 편집 화면에 `Trim(X)` 4밴드 암전 크롭 마스크, `Inspect` A/B·Onion·Diff 범례 HUD, 하단 도크 상단 토스트(`✓`/`!` 벡터 아이콘), `WM_CTLCOLORSTATIC` 통합 및 다크 스크롤바(`DarkMode_Explorer`), `ANTIALIASED_QUALITY` 말풍선 스탬프, 단독 메모 카드 `[A]` 헤더 생략, 고정 창 Win11 둥근 모서리(`DWMWA_WINDOW_CORNER_PREFERENCE`), 32비트 알파 트레이 아이콘(`CreateIconIndirect`), `brand_icon` 기반 MSIX 타일(`--export-icons`), `Tab`/`Shift+Tab` 버튼 포커스 링과 상황별 커서를 적용했습니다.

### 성능 개선

- PNG 행 스트리밍 디코딩(`next_row()`, 36MP 피크 RAM 절반 감소)과 고속 인코딩(`Compression::Fastest` + `Filter::Up` + 256 KiB 버퍼), 128 KiB `BufWriter` 저장을 적용했습니다.
- SDF 렌더러의 정수 시프트 `div255`, `fill_circle` O(R) 스팬 분할, `soft_shadow`/`stroke_rounded_rect` 1D 수직 LUT, `compare::highlight_offset` 동일 픽셀 빠른 경로, `wipe_oriented` 무할당 시프트, `align` Branch-and-Bound 조기 컷오프를 적용했습니다.
- `Shot`/`Inspect`/`Pin`/`Session` 이미지 공유를 `Arc<Image>` 무복사 경로로 전환하고, 체크포인트 RAM 상한(≤64 MiB)·`Pair`/`Inspect` 진입 시 체크포인트 해제, `Inspect` 별도 좌/우/차이 미리보기 캐시, `ensure_resampled` 버퍼 재사용, `WM_APP_TASK` 이벤트 푸시 기상, WinRT OCR `op.when()` + `Condvar`(12ms 폴링 제거), `visible_windows` WGC 병렬 실행 및 `GetWindowRect` 사전 필터, 선택 암전 단일 패스, Edit 색상 호버 부분 무효화(`invalidate_rect`), 숨김 시 1×1 창 축소를 적용했습니다.

### 안정성 · 보안 · 프라이버시 및 아키텍처

- 클립보드 프라이버시 3종 플래그(`ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory`, `CanUploadClipboardDataToCloud`)를 모두 적용하고, 자식 `EDIT`의 `WM_COPY`/`WM_CUT`도 서브클래싱해 동일 보호 경로로 라우팅했습니다.
- `WM_WTSSESSION_CHANGE`(`Win+L`/원격 연결 해제) 및 `WM_POWERBROADCAST` 시 캡처 프레임을 즉시 폐기하고, 모달 중 브로드캐스트(`TaskbarCreated` 재시도·`WM_DISPLAYCHANGE`·`WM_POWERBROADCAST`)와 `WM_DPICHANGED` 처리를 보강했습니다.
- `ChannelMask` 시프트 오버플로, `biPlanes != 1`, PNG 160 MiB 디코더 상한, `Area::clip`/`map` 극단 좌표, `align` 4K 위상 앨리어싱·경계 드리프트(고정 내부 ROI), `Surface` 재진입 가드, WGC 픽셀 형식/피치 검증 및 `MappedGuard` RAII, 파일 읽기 TOCTOU 방지 64 MiB 제한 + WIC 4종 코덱 허용 목록, `packaging/ici.manifest`(`PerMonitorV2`, `longPathAware`), `App::Drop`/`MutexGuard` RAII, `save.rs` 유일 비테스트 `.unwrap()` 제거를 완료했습니다.
- `task`(전용 풀 분리), `zoom`, `inspect`, `keymap`, `pin_math`, `edit/{mark,measure,shot}`를 크로스플랫폼 라이브러리로 승격하고, 루트 MIT `LICENSE`, `clippy::unwrap_used` 경고, `ubuntu-latest` CI 게이트, `ui_tests.rs` 6개 시나리오 분리, `smoke.rs` 확장 및 `build.ps1` 런타임 전용 라이선스 수집을 적용했습니다.

## 0.2.0 · 2026-12-29

### 선택 · 고정(Pin) · 입력 경로 확장

- 호출 시점의 현재 모니터 내 가시 창 경계(`DWMWA_EXTENDED_FRAME_BOUNDS`)를 감지하는 **창 자동 스냅**(**W** 전환, 단일 클릭 선택)을 추가했습니다.
- 선택 드래그 중 **Space**로 영역 전체 이동, **Shift**로 1:1 정사각형 고정을 지원합니다.
- 이전 선택 좌표(16바이트, 프레임 미보관)를 기억해 B 선택 시 **G**(A와 같은 위치 원클릭 선택) 및 트레이 **같은 위치 다시 선택**을 제공합니다.
- 명시적 요청 시에만 클립보드 이미지를 읽는 트레이 **클립보드 이미지 열기**, 편집 중 **Ctrl + V**(B 참고 화면 불러오기), 그리고 **JPEG · BMP · WebP** 정지 이미지 열기(EXIF 방향 보정 및 흰색 알파 평탄화)를 추가했습니다.
- 고정 창(`Pin`)에 **우클릭 미니 메뉴**(복사·PNG 저장·OCR·다시 편집·**클릭 투과**·접기/펼치기·닫기), **더블클릭 접기/펼치기**, 포커스 단축키(`Esc`·`C`·`Ctrl+S`·`T`·`E`), 트레이 **고정 창 클릭 투과 해제**를 추가했습니다.

### A·B 대조(Inspect)와 전달 카드(Pair)

- 대조 화면에 ±16px 자동 위치 맞춤(**G**, 3단계 박스 피라미드 SAD 탐색)과 **Alt + 방향키** 1px 수동 미세 정렬을 추가했습니다.
- **O** 반투명 겹쳐 보기(Onion Skin), **F** A↔B 번갈아 보기(Flicker), **H** 세로/가로 분할 축 전환, 대조 화면 2×·4×·8× 확대·이동을 추가했습니다.
- 차이 강조 히트맵이 원본 휘도 대비를 보존하도록 개선해 변경 영역 안의 글자와 경계가 그대로 읽히며, 변경 영역 외곽 가이드를 표시합니다.
- A·B 전달 카드를 콘텐츠 크기에 맞춘 적응형 너비로 개선하고, 가로로 넓은 캡처에는 자동 세로(위·아래) 배치와 **L** 전환을 지원합니다.

### 편집·주석과 OCR 고도화

- 비파괴 주석 선택·이동·삭제(**E** 도구, 드래그·방향키 이동, **Delete** 삭제)와 다중 체크포인트 Undo를 추가했습니다.
- **H** 형광펜(밝은/어두운 배경 모두 글자를 유지하는 곱하기·틴트 강조), **K** 이미지 위 텍스트 말풍선(ClearType 한글 라벨 스탬프), **G** 스마트 픽셀 측정(드래그 거리 및 빈 공간 클릭 시 UI 경계 자동 스냅)을 추가했습니다.
- 드래그 중 **Shift** 각도(45°)·정사각형·수평/수직 스냅을 지원합니다.
- OCR에 경계 색 기반 자동 여백 패딩(20px), 혼합 테마 밴드별 적응형 2× 선명화, 수평 구간 투영 기반 표 재구성(우측 정렬 숫자 대응), **Ctrl+4** Markdown 표, 원본 이미지 인식 단어 밑줄 오버레이, 설치된 Windows OCR 언어 동적 감지를 추가했습니다.

### 디자인과 사용성

- 순수 Rust SDF 안티앨리어싱 2D 렌더러(`src/canvas.rs`)를 도입해 화살표, 강조 상자, 순번 배지(벡터 숫자), 플로팅 도크·버튼 모서리의 계단 현상을 제거했습니다.
- 하단 툴바를 플로팅 도크로 정리하고 미니멀 벡터 아이콘, 단축키 키캡, 비활성 상태 표시, 다크 스크린샷 경계 테두리, 실시간 HEX 색상 미리보기, 클릭 가능한 배율(`100%~800%`) 필을 추가했습니다.
- OCR·메모 입력창(`EDIT`)에 다크 테마(`WM_CTLCOLOREDIT`)와 민트 포커스 테두리를 적용해 오버레이와 시각적으로 통합했습니다.
- `F1` 도움말을 모달 알림창 대신 인라인 단축키 치트시트 오버레이로 교체하고, 오버레이 내 안내·오류는 비차단 토스트로 표시합니다.
- 실행 파일 아이콘과 트레이 아이콘을 단일 공유 안티앨리어싱 SDF 렌더러(`src/brand_icon.rs`)로 통일하고, 트레이 아이콘을 시스템 DPI(`GetSystemMetricsForDpi`)에 맞춰 생성합니다.

### 안정성과 성능

- 클립보드 이미지 읽기에서 `CF_DIBV5` 우선 조회, `BI_BITFIELDS`·`BI_ALPHABITFIELDS` 임의 채널 마스크 해석, 알파 채널 흰색 평탄화(0-알파 GDI 비트맵 보호 포함)를 지원하고, 데스크톱 이벤트 핸들러의 `.unwrap()` 의존을 `Session::active_shot()` 기반 안전 분기로 정리했습니다.
- 선택 드래그 중 **Space** 키가 선택을 조기 확정하던 문제를 수정해 영역 이동이 정상 동작하고 화면 경계에서도 크기가 유지되도록 보강했습니다.
- 둥근 필(Pill) 테두리(`stroke_rounded_rect`)에서 큰 반지름 모서리가 잘리던 현상을 수정하고, 화살표·형광펜 SDF 스캔라인 클리핑과 `sqrt` 전환으로 대각선 주석 렌더링을 최대 수십 배 가속했습니다.
- `auto_align`을 3단계 박스 피라미드(`u8` 휘도 평면)로 재설계해 자동 위치 맞춤 시간을 대폭 단축하고, `Inspect` 겹쳐 보기(Onion) 드래그를 뷰포트 버퍼 직접 블렌딩으로 전환했습니다.
- 2× OCR 선명화(`enhance`)의 중간 버퍼를 `u8`로 축소해 메모리 사용량을 절감하고, 비파괴 주석의 다중 체크포인트와 연속 방향키 이동 히스토리 병합을 적용했습니다.
- `available_ocr_languages()`를 독립 MTA 워커 스레드 + 세션 캐시로 옮겨 파일 대화상자(STA) 이후 언어 감지가 실패하던 문제를 해결했습니다.
- 메뉴·파일 저장/열기·확인 대화상자 실행 중에도 오버레이·고정 창 페인트와 다크 `EDIT` 배경이 유지되도록 모달 호출을 `APP` 점유 밖으로 분리하고, B 선택 대기 중 고정 창 OCR/편집 진입 시 대상 이미지가 정확히 열리도록 보강했습니다.
- 캡처·지연·OCR 타이머 수명을 단일 상태(`sync_timer`)로 관리해 취소나 오류 뒤 타이머가 남는 문제를 해결했습니다.
- A 화면 복귀(`resume`) 시 최소 배율 하한(`0.5`)을 일관 적용하고, 2× 확대 OCR은 덮어쓰기 확인 전에 `2048 × 2048` 크기 제한을 먼저 검증합니다.
- Windows 11 캡처 시 노란 테두리 표시를 억제(`SetIsBorderRequired(false)`)하고, 5ms 폴링 대신 `FrameArrived` 이벤트 대기로 전환했습니다.
- 확대경(`L`)을 GDI 브러시 반복 생성 대신 직접 픽셀 기록으로 전환하고, 편집 드래그 시 뷰포트 스크래치 버퍼와 고정 창(`Pin`) 표면을 재사용합니다.
- 디스플레이 해상도 변경·모니터 분리 시 화면 밖으로 나간 고정 창을 유효 모니터 안으로 자동 재보정합니다.
- PNG 원자적 저장 교체에 Windows 파일 잠금 제한 재시도를 추가하고, 타임스탬프 기본 파일명(`ici-YYYYMMDD-HHMMSS.png`)과 복사·저장 완료 트레이 피드백을 제공합니다.
- 단축키·잉크 색·선 굵기 변경 시 휴대용 우선 `ici.ini`(%LOCALAPPDATA% 폴백)로 최소 설정을 유지합니다. 자가 시험(`--self-test`)에 `USER` 객체 누수 검사를 추가했습니다.

## 0.1.0 · 2026-12-28

Windows 11 x64용 **ici. Just point.** 첫 버전입니다.

### 화면에서 바로 시작하기

- Ctrl + Alt + I 또는 트레이 아이콘으로 호출합니다. 단축키가 사용 중이면 대체 조합을 찾습니다. 트레이에서 PNG 열기, 3초 뒤 선택, 실제 화면을 읽지 않는 A·B 연습을 지원합니다.
- 드래그 전 Tab이나 1~4로 편집·복사·글자 읽기·고정을 고릅니다. 확대경과 방향키로 정밀 선택하고 HEX 색상을 복사할 수 있습니다.
- 로컬 Windows OCR로 원문·한 줄·탭 구분 표를 읽고 각각 교정합니다. 작은 글자에는 밝기를 보정한 2배 확대 재인식을 제공합니다. 다시 읽기 전에 기존 교정 내용을 바꿀지 확인합니다.

### 표시하고 전달하기

- 화살표, 강조 상자, 불투명 가림, 순번, 색상, 선 굵기, 다시 자르기와 한글 메모를 지원합니다. 선택당 최대 300개 변경을 되돌리거나 다시 실행합니다.
- 편집 중 포인터 기준 2·4·8배 확대와 가운데 버튼 이동을 지원합니다. 가림과 색상 추출은 원본 좌표에 맞춥니다. 확대 배율은 결과물 크기를 바꾸지 않습니다.
- 참고 이미지는 6장, 합계 4천만 픽셀까지 고정합니다. 각 창을 독립적으로 이동·확대하고 투명도를 조절하거나 원래 해상도로 다시 복사합니다.
- A와 B를 나란히 놓고 배치·색상·간격 등 원하는 변화와 유지할 부분을 한 장으로 전달합니다. Q로 같은 크기를 선택한 뒤 D로 분할선을 움직이거나 RGB 허용차별 차이와 변경 범위를 확인합니다. 크기가 다른 경우에는 변경률을 표시하지 않습니다.

### 성능과 안정성

- 선택할 때만 배경을 보관하고 선택이 끝나면 전체 프레임을 버립니다. 가림은 복사·PNG·OCR·화면 대조에 모두 반영됩니다. 되돌리기 복원에 실패해도 마지막 가림과 이력을 유지합니다.
- 편집과 대조 중 표시 크기에 맞춘 이미지와 글꼴을 재사용합니다. 같은 크기의 비트맵을 직접 복사하고, 굵은 화살표는 브러시 가장자리만 다시 그립니다. PNG는 행 단위로 인코딩하고 클립보드 비트맵의 중간 복사를 줄였습니다.
- 캡처와 OCR의 취소, 동시 작업 한도와 응답 기한을 적용합니다. Windows 11 빌드 26200에서 캡처 정리 중 프로세스가 종료되던 문제를 해결했습니다. 클립보드를 잠깐 사용할 수 없을 때는 제한된 횟수만 다시 시도합니다.
- 잘린 PNG와 애니메이션을 거절하고 투명 영역을 흰색에 합성합니다. 같은 폴더에서 임시 파일을 쓰고 동기화한 뒤 지정한 파일과 교체합니다.

### 배포와 검증

- 휴대용 ZIP, SHA-256, 의존성 고지, 합성 화면을 담은 사용 안내서를 제공합니다. 실행 파일에 고해상도 아이콘과 제품 정보를 넣고 매니페스트와 버전을 대조합니다.
- Windows에서 격리된 편집 창 입력, 시험 창 캡처, 일회용 러너의 클립보드 복사, 압축 해제한 프로그램의 합성 시험을 검증합니다. 합성 편집 100회 반복과 4K 그리기 시간 측정을 포함합니다.
- 패키지 구조를 확인하는 서명 전 MSIX를 CI에서 생성합니다. OCR은 언어 팩과 실행 환경에 따라 사용할 수 없거나 잘못 읽을 수 있습니다.
