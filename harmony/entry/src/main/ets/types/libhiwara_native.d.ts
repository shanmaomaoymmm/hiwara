declare module 'libhiwara_native.so' {
  export function setDataDir(path: string): void;
  export function invoke(cmd: string, argsJson: string): string;
  export function takeEvents(): string[];
}
