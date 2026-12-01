import { useEffect } from "react";
import { refreshDefaultApp } from "../stores/defaultApp";

/** 挂载时查询一次默认看图工具的状态，之后窗口每次重新获得焦点（如从系统设置回来）再查一次。 */
export function useDefaultAppStatus(): void {
  useEffect(() => {
    void refreshDefaultApp();
    const onFocus = () => void refreshDefaultApp();
    window.addEventListener("focus", onFocus);
    return () => window.removeEventListener("focus", onFocus);
  }, []);
}
