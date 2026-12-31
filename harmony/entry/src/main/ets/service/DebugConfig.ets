import BuildProfile from 'BuildProfile';

const FORCE_WEB_DEBUG: boolean = false;
const FORCE_PANEL: boolean = false;

export class DebugConfig {
  static readonly buildMode: string = BuildProfile.DEBUG ? 'debug' : 'release';
  static readonly webDebugging: boolean = BuildProfile.DEBUG || FORCE_WEB_DEBUG;
  static readonly panel: boolean = (BuildProfile.DEBUG || FORCE_PANEL) && DebugConfig.webDebugging;

  static log(msg: string): void {
    console.info(`[Hiwara] ${msg}`);
  }

  static warn(msg: string): void {
    console.warn(`[Hiwara] ${msg}`);
  }
}
