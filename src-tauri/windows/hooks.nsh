; Glance 安装器钩子：注册“打开方式”与目录右键菜单。
; 只写 OpenWithProgids 与“应用能力”登记，不写扩展名键的默认值，不碰用户已选的默认程序。
; 根键一律 SHCTX：当前用户安装写 HKCU，所有用户安装写 HKLM。

!macro NSIS_HOOK_POSTINSTALL
  ; 菜单文字随安装语言：简体中文 2052，其余英文
  Push $0
  ${If} $LANGUAGE == 2052
    StrCpy $0 "用 Glance 打开"
  ${Else}
    StrCpy $0 "Open with Glance"
  ${EndIf}

  WriteRegStr SHCTX "Software\Classes\Glance.Image" "" "Image"
  WriteRegStr SHCTX "Software\Classes\Glance.Image\DefaultIcon" "" '$INSTDIR\${MAINBINARYNAME}.exe,0'
  WriteRegStr SHCTX "Software\Classes\Glance.Image\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'

  WriteRegStr SHCTX "Software\Classes\.png\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.jpg\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.jpeg\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.webp\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.gif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.bmp\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.heic\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.heif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.avif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.svg\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.tga\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.tif\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.tiff\OpenWithProgids" "Glance.Image" ""
  WriteRegStr SHCTX "Software\Classes\.psd\OpenWithProgids" "Glance.Image" ""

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
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".svg" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tga" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tif" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".tiff" "Glance.Image"
  WriteRegStr SHCTX "Software\Glance\Capabilities\FileAssociations" ".psd" "Glance.Image"
  WriteRegStr SHCTX "Software\RegisteredApplications" "Glance" "Software\Glance\Capabilities"

  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance" "" $0
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance" "Icon" '$INSTDIR\${MAINBINARYNAME}.exe,0'
  WriteRegStr SHCTX "Software\Classes\Directory\shell\Glance\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance" "" $0
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance" "Icon" '$INSTDIR\${MAINBINARYNAME}.exe,0'
  WriteRegStr SHCTX "Software\Classes\Directory\Background\shell\Glance\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%V"'

  Pop $0
  ; 通知资源管理器刷新关联
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  DeleteRegKey SHCTX "Software\Classes\Glance.Image"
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
  DeleteRegValue SHCTX "Software\Classes\.svg\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.tga\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.tif\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.tiff\OpenWithProgids" "Glance.Image"
  DeleteRegValue SHCTX "Software\Classes\.psd\OpenWithProgids" "Glance.Image"
  System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
!macroend
