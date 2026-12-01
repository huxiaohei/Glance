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
}
