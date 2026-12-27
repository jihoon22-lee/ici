# ici 개발 규약

가장 먼저 [제품 원칙](PRODUCT.md)을 읽는다. **보고 있는 것을 가리키면, 하려던 일을 그 자리에서 끝낼 수 있다.**
새 기능은 사용자가 어디서 멈추고 어떤 단계가 사라지는지 설명한다.

- Windows 11 x64용 개인 데스크톱 도구다. Rust 1.99.1과 Cargo.lock을 쓴다. 전역 설치, 관리자 권한, 로그인과 네트워크 없이 기본 동작이 가능해야 한다.
- 호출 전 화면을 읽지 않는다. 선택한 뒤 전체 프레임을 버린다. 자동 저장, 외부 전송, 키 기록, 실제 사용자 창 조작은 하지 않는다. 테스트는 합성 입력과 격리된 대상을 사용한다.
- 시스템 CA·프록시를 존중한다. 실행 중 암묵적으로 다운로드하지 않는다. 새 의존성의 출처와 라이선스를 검토하고 실제 배포물에 고지를 포함한다.
- main 직접 작업 금지. 작업별 브랜치에서 의미 단위로 Conventional Commit을 남기고 변경에 맞춰 README와 CHANGELOG를 갱신한다. GitHub PR의 최신 Merge Gate가 성공한 뒤 squash 병합하고 작업 브랜치를 정리한다. 릴리스는 별도 결정이다.
- cargo fmt --all -- --check, cargo clippy --all-targets --locked -- -D warnings, cargo test --locked를 실행한다. Windows 동작은 Windows에서 확인하고 미확인 항목은 구분한다. 워크플로 변경은 actionlint도 실행한다.
- 공유 호스트의 무거운 빌드·전체 시험은 관리자가 제공한 /tmp/paseo-products-20261028-heavy.lock을 flock으로 공유한다. 직접 만들거나 지우지 않는다. 병렬도는 최대 2다. 빌드 출력은 프로젝트 target에 둔다.
