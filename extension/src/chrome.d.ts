// 只声明用到的 chrome.* 接口，不引入 @types/chrome。后面的任务按需补。
declare namespace chrome {
  namespace runtime {
    interface Port {
      name: string;
      postMessage(message: unknown): void;
      disconnect(): void;
      onMessage: { addListener(cb: (message: any) => void): void };
      onDisconnect: { addListener(cb: () => void): void };
    }
    const lastError: { message?: string } | undefined;
    function connectNative(application: string): Port;
    function getManifest(): { version: string };
    const onMessage: {
      addListener(cb: (message: any, sender: unknown, sendResponse: (r?: unknown) => void) => boolean | void): void;
    };
    const onInstalled: { addListener(cb: () => void): void };
    const onStartup: { addListener(cb: () => void): void };
    function sendMessage(message: unknown): Promise<any>;
    function openOptionsPage(): Promise<void>;
    const id: string;
  }
  namespace scripting {
    function executeScript(injection: { target: { tabId: number; frameIds?: number[] }; files: string[] }): Promise<unknown[]>;
  }
  namespace i18n {
    function getMessage(key: string, substitutions?: string | string[]): string;
    function getUILanguage(): string;
  }
  namespace storage {
    interface Area {
      get(keys?: string | string[] | null): Promise<Record<string, any>>;
      set(items: Record<string, unknown>): Promise<void>;
      remove(keys: string | string[]): Promise<void>;
    }
    const local: Area;
  }
  interface Tab {
    id?: number;
    url?: string;
    title?: string;
    windowId?: number;
    active?: boolean;
  }
  namespace tabs {
    function sendMessage(tabId: number, message: unknown, options?: { frameId?: number }): Promise<any>;
    function get(tabId: number): Promise<Tab>;
    function query(info: { active?: boolean; currentWindow?: boolean }): Promise<Tab[]>;
    function captureVisibleTab(windowId: number, options: { format: "png" | "jpeg" }): Promise<string>;
  }
  namespace contextMenus {
    interface CreateProperties {
      id: string;
      title?: string;
      parentId?: string;
      contexts?: string[];
      type?: "normal" | "separator";
      enabled?: boolean;
    }
    interface OnClickData {
      menuItemId: string | number;
      srcUrl?: string;
      pageUrl?: string;
      frameId?: number;
    }
    function create(props: CreateProperties, cb?: () => void): void;
    function removeAll(): Promise<void>;
    const onClicked: { addListener(cb: (info: OnClickData, tab?: Tab) => void): void };
  }
}
