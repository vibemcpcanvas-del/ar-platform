# adaptive-runner-v4 배포 및 개발 통합 패키지

Windows 11용 KMDF 커널 모드 HID 필터 드라이버(`ar_hid_filter.sys`)와 Tauri v2 + Rust 기반 시퀀스 자동화 엔진(`adaptive-runner-v4.exe`)의 통합 패키지입니다.

---

## 1. 폴더 구조

```text
adaptive-runner-v4-full-release/
├── README.md                  # 본 설치 및 사용 설명서
├── install/                   # [빌드 불필요] 컴파일·서명 완료된 즉시 설치 패키지
│   ├── install.bat            # 원클릭 드라이버·필터 설치 (관리자 자동 승격)
│   ├── uninstall.bat          # 드라이버 및 UpperFilters 제거
│   ├── adaptive-runner-v4.exe # 메인 데스크톱 애플리케이션
│   ├── ar-filter-installer.exe# 레지스트리 백업 및 UpperFilters 안전 관리 CLI
│   ├── ar_hid_filter.sys      # 테스트 서명된 KMDF HID 상부 필터 드라이버
│   ├── ar_hid_filter.inf      # 드라이버 설치 정보 파일
│   └── ar_hid_filter.cat      # 로컬 시간대 기준 서명 카탈로그 파일
└── source/                    # [재빌드용] 전체 소스 코드 및 원클릭 빌드 스크립트
    ├── build-and-install.bat  # 로컬 빌드 → 서명 → 설치 원클릭 실행 파일
    ├── build-and-install.ps1  # Rust + WDK MSBuild 자동화 스크립트
    ├── package-release.ps1    # 통합 배포 ZIP 재생성 스크립트
    ├── driver/                # KMDF 커널 필터 드라이버 C 소스 및 vcxproj
    ├── src-tauri/             # Rust 상태 머신(FSM)·IOCTL·실행 엔진 소스
    ├── ui/                    # 프론트엔드 HTML/CSS/JS 소스
    └── docs/                  # 상태 머신 계약(state-machine-contract.md) 등 문서
```

---

## 2. 빌드 없이 즉시 설치하기 (`install\` 폴더)

1. 압축을 푼 뒤 `install\install.bat`을 **더블클릭**합니다. (관리자 권한 확인 창이 뜨면 **예** 선택)
2. 스크립트가 자동으로 다음 작업을 수행합니다.
   - `bcdedit /set testsigning on` 활성화 (Secure Boot가 켜져 있다면 BIOS에서 먼저 비활성화 필요)
   - 드라이버 서명 인증서를 로컬 루트(`Root`) 및 신뢰할 수 있는 게시자(`TrustedPublisher`) 저장소에 등록
   - `pnputil /add-driver ar_hid_filter.inf /install`로 PnP 드라이버 등록
   - `ar-filter-installer.exe install`로 기존 필터 백업(`ar_upperfilters_backup.json` 생성) 후 `kbdclass`/`mouclass` 직전에 `ArHidFilter` 삽입
3. 안내에 따라 **Windows를 재부팅**합니다.
4. 재부팅 후 `install\adaptive-runner-v4.exe`를 **우클릭 → 관리자 권한으로 실행**합니다.
   - 상단 우측 배지에 초록색 **`KERNEL READY`**가 표시되면 드라이버 통신이 정상 연결된 것입니다.

> **주의:** `install\` 폴더에 생성되는 `ar_upperfilters_backup.json` 파일을 삭제하지 마세요. 문제 발생 시 안전 모드에서 `ar-filter-installer.exe restore`로 복구할 때 사용됩니다.

---

## 3. 앱 사용 순서 (S1 → S8 상태 머신 흐름)

1. **1번 패널 (`Sequence Intent`):**
   - 입력창에 실행할 동작을 작성하고 **`Map Intent (S1 → S3)`** → **`Approve (S3 → S4)`**를 순서대로 클릭합니다.
   - 예시 DSL:
     ```text
     id: sample-task
     name: Sample Task
     type hello world
     key ENTER
     ```
2. **2번 패널 (`Visual Verification & Keyring Vault`):**
   - `secret <ALIAS>` 단계를 포함한 경우 Windows 자격 증명 관리자에 값을 저장한 뒤 **`Save & Verify (S4 → S5)`**를 클릭합니다. (시크릿이 없으면 바로 **`Save & Verify (S4 → S5)`** 클릭)
3. **3번 패널 (`Target Window Lock & Arm`):**
   - **`Refresh`**를 눌러 대상 창을 선택한 뒤 **`Lock target HWND in authority_guard.rs (S5 → S6)`**를 체크합니다.
   - 앱 창 우측 상단 닫기(**`X`**) 버튼을 눌러 시스템 트레이로 최소화하면 **`S7Armed`** 상태가 됩니다.
4. **실행 및 긴급 중단:**
   - 잠금 지정한 대상 창에 포커스를 둔 상태에서 **`Caps Lock`** 키를 누르면 커널 드라이버를 통해 입력이 실행됩니다.
   - 실행 중 즉시 중단하려면 **`ESC`** 키를 누릅니다.

---

## 4. 소스 코드 수정 후 재빌드하기 (`source\` 폴더)

- **필수 요구 사항:** Rust(MSVC 툴체인), Visual Studio 2022 Build Tools(C++ 데스크톱 개발 + Spectre 완화 라이브러리), NuGet(WDK 패키지 자동 복원용)
- `source\build-and-install.bat`을 실행하면 Rust 테스트·릴리스 빌드 → MSBuild(`/p:Inf2CatUseLocalTime=true`) 드라이버 빌드 → 로컬 자체 서명 → 드라이버 등록까지 한 번에 수행됩니다.

---

## 5. 제거 방법

- `install\uninstall.bat`을 더블클릭해 실행한 뒤 Windows를 재부팅하면 `ArHidFilter`가 레지스트리와 드라이버 저장소에서 완전히 제거됩니다.