; Glance 安装器钩子：注册“打开方式”与目录右键菜单。
; 只写 OpenWithProgids 与“应用能力”登记，不写扩展名键的默认值，不碰用户已选的默认程序。
; 根键一律 SHCTX：当前用户安装写 HKCU，所有用户安装写 HKLM。

; 浏览器扩展的本机通道（Native Messaging）：主机名、清单文件与 Chrome / Edge 的登记。
; 与 src/collect/register.rs 的 HOST_NAME 一致；清单里的 allowed_origins 与 collect/ids.rs 的商店 ID 一致（Chrome 与 Edge 各一个）。
; 启动时 register.rs 会比较白名单，不一致就改写 HKCU 的清单；补商店 ID 时这里要同步改。
!ifndef HOST_NAME
  !define HOST_NAME "app.glance.collector"
!endif

; 把 $0 里的每个反斜杠写成两个（JSON 转义），结果放回 $0。
Function GlanceEscapeBackslash
  Push $1
  Push $2
  Push $3
  StrCpy $1 ""
  StrCpy $2 0
  glance_esc_loop:
    StrCpy $3 $0 1 $2
    StrCmp $3 "" glance_esc_done
    StrCmp $3 "\" glance_esc_bs 0
    StrCpy $1 "$1$3"
    Goto glance_esc_next
  glance_esc_bs:
    StrCpy $1 "$1\\"
  glance_esc_next:
    IntOp $2 $2 + 1
    Goto glance_esc_loop
  glance_esc_done:
  StrCpy $0 $1
  Pop $3
  Pop $2
  Pop $1
FunctionEnd

!macro NSIS_HOOK_POSTINSTALL
  ; 菜单文字随安装语言：简体中文 2052，其余英文
  Push $0
  ${If} $LANGUAGE == 2052
    StrCpy $0 "用 Glance 打开"
  ${Else}
    StrCpy $0 "Open with Glance"
  ${EndIf}

  ; 两个 ProgID：Glance.Image 管系统（WIC）能解码的格式，挂上系统自带的缩略图处理程序 PhotoThumbnailProvider，
  ; 否则 Glance 设为默认后，WebP / HEIC / AVIF 等在资源管理器里出不了缩略图、只显示应用图标；
  ; Glance.Image.Other 管 SVG、TGA、PSD，不挂缩略图处理程序，免得盖掉别的软件给这几种装好的缩略图。
  ; 文件图标用“图片文件”图标 image-file.ico（tauri.windows.conf.json 的 resources 装到 $INSTDIR），不用应用图标：
  ; 出不了缩略图时（如没装 WebP 图像扩展的 WebP）资源管理器显示它，免得看着像图片变成了应用图标。
  WriteRegStr SHCTX "Software\Classes\Glance.Image" "" "Image"
  WriteRegStr SHCTX "Software\Classes\Glance.Image\DefaultIcon" "" '$INSTDIR\image-file.ico,0'
  WriteRegStr SHCTX "Software\Classes\Glance.Image\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "Software\Classes\Glance.Image\ShellEx\{e357fccd-a995-4576-b01f-234630154e96}" "" "{C7657C4A-9F68-40fa-A4DF-96BC08EB3551}"
  WriteRegStr SHCTX "Software\Classes\Glance.Image.Other" "" "Image"
  WriteRegStr SHCTX "Software\Classes\Glance.Image.Other\DefaultIcon" "" '$INSTDIR\image-file.ico,0'
  WriteRegStr SHCTX "Software\Classes\Glance.Image.Other\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'

  WriteRegStr SHCTX "Software\Classes\.png\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.jpg\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.jpeg\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.webp\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.gif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.bmp\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.heic\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.heif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.avif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.svg\OpenWithProgids" "Glance.Image.Other" ""
  WriteRegStr SHCTX "Software\Classes\.tga\OpenWithProgids" "Glance.Image.Other" ""
  WriteRegStr SHCTX "Software\Classes\.tif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.tiff\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.psd\OpenWithProgids" "Glance.Image.Other" ""

  ; 登记“应用能力”：Glance 出现在“设置 → 默认应用”里，应用内“设为默认”能直接跳到 Glance 这一页
  WriteRegStr SHCTX "Software\Glance\Capabilities" "ApplicationName" "Glance"
  WriteRegStr SHCTX "Software\Glance\Capabilities" "ApplicationDescription" "Glance"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".png" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".jpg" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".jpeg" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".webp" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".gif" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".bmp" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".heic" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".heif" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".avif" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".svg" "Glance.Image.Other"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tga" "Glance.Image.Other"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tif" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tiff" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".psd" "Glance.Image.Other"
  WriteRegStr SHCTX "Software\RegisteredApplications" "Glance" "Software\Glance\Capabilities"

  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance" "" $0
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance" "Icon" '$INSTDIR\${MAINBINARYNAME}.exe,0'
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance" "" $0
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance" "Icon" '$INSTDIR\${MAINBINARYNAME}.exe,0'
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%V"'

  ; 浏览器扩展的本机通道：写清单，再让 Chrome / Edge 指向它
  Push $0
  Push $1
  StrCpy $0 "$INSTDIR\${MAINBINARYNAME}.exe"
  Call GlanceEscapeBackslash
  FileOpen $1 "$INSTDIR\${HOST_NAME}.json" w
  FileWrite $1 '{"name": "${HOST_NAME}", "description": "Glance", "path": "$0", "type": "stdio", "allowed_origins": ["chrome-extension://lnpfjfbbplkklnapmhfcdjfkhmjpojhl/", "chrome-extension://agkmicnkaancgcalcadmmofplfagbhke/"]}$\r$\n'
  FileClose $1
  WriteRegStr SHCTX "Software\Google\Chrome\NativeMessagingHosts\${HOST_NAME}" "" "$INSTDIR\${HOST_NAME}.json"
  WriteRegStr SHCTX "Software\Microsoft\Edge\NativeMessagingHosts\${HOST_NAME}" "" "$INSTDIR\${HOST_NAME}.json"
  Pop $1
  Pop $0

  Pop $0
  ; 通知资源管理器刷新关联
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegKey SHCTX "Software\Google\Chrome\NativeMessagingHosts\${HOST_NAME}"
  DeleteRegKey SHCTX "Software\Microsoft\Edge\NativeMessagingHosts\${HOST_NAME}"
  Delete "$INSTDIR\${HOST_NAME}.json"
  DeleteRegKey SHCTX "Software\Classes\Glance.Image"
  DeleteRegKey SHCTX "Software\Classes\Glance.Image.Other"
  DeleteRegValue SHCTX "Software\RegisteredApplications" "Glance"
  DeleteRegKey SHCTX "Software\Glance\Capabilities"
  DeleteRegKey /ifempty SHCTX "Software\Glance"
  DeleteRegKey SHCTX "Software\Classes\Directory\shell\Glance"
  DeleteRegKey SHCTX "Software\Classes\Directory\Background\shell\Glance"
  DeleteRegValue SHCTX "Software\Classes\.png\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.jpg\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.jpeg\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.webp\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.gif\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.bmp\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.heic\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.heif\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.avif\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.svg\OpenWithProgids" "Glance.Image.Other"
  DeleteRegValue SHCTX "Software\Classes\.tga\OpenWithProgids" "Glance.Image.Other"
  DeleteRegValue SHCTX "Software\Classes\.tif\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.tiff\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.psd\OpenWithProgids" "Glance.Image.Other"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
