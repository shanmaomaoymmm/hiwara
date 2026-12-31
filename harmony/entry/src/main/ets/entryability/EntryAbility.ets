import { AbilityConstant, ConfigurationConstant, UIAbility, Want } from '@kit.AbilityKit';
import { BusinessError, deviceInfo } from '@kit.BasicServicesKit';
import { hilog } from '@kit.PerformanceAnalysisKit';
import { display, window } from '@kit.ArkUI';

const DOMAIN = 0x0000;

export default class EntryAbility extends UIAbility {
  onCreate(want: Want, launchParam: AbilityConstant.LaunchParam): void {
    this.context.getApplicationContext().setColorMode(ConfigurationConstant.ColorMode.COLOR_MODE_NOT_SET);
    hilog.info(DOMAIN, 'hiwara', '%{public}s', 'Ability onCreate');
  }

  onDestroy(): void {
    hilog.info(DOMAIN, 'hiwara', '%{public}s', 'Ability onDestroy');
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    windowStage.loadContent('pages/Index', (err) => {
      if (err.code) {
        hilog.error(DOMAIN, 'hiwara', 'Failed to load the content: %{public}s', JSON.stringify(err));
        return;
      }
      const type: string = deviceInfo.deviceType;
      if (type === '2in1' || type === '2in1_foldable' || type === 'pc_all') {
        windowStage.getMainWindow((winErr: BusinessError, mainWindow: window.Window) => {
          if (winErr.code) {
            hilog.warn(DOMAIN, 'hiwara', 'Get main window failed: %{public}s', JSON.stringify(winErr));
            return;
          }
          AppStorage.setOrCreate('harmonyWindow', mainWindow);
          try {
            // Hiwara 前端沿用桌面端 Tauri 系统标题栏，没有自绘标题栏，
            // 因此 2in1 上保留系统窗框与最小化/最大化/关闭三键。
            mainWindow.setWindowDecorVisible(true);
            mainWindow.setWindowTitleButtonVisible(true, true, true);
            // resize 单位为 px，按屏幕密度换算，保持与 tauri.conf.json
            // 一致的 1000x600 客户区（外加系统标题栏高度）。
            const density: number = display.getDefaultDisplaySync().densityPixels;
            const props: window.WindowProperties = mainWindow.getWindowProperties();
            const decorPx: number = props.windowRect.height - props.drawableRect.height;
            const decorHeight: number = decorPx > 0 ? decorPx : Math.round(38 * density);
            const targetW: number = Math.round(1000 * density);
            const targetH: number = Math.round(600 * density) + decorHeight;
            mainWindow.resize(targetW, targetH).catch((resizeErr: BusinessError) => {
              hilog.warn(DOMAIN, 'hiwara', 'Resize main window failed: %{public}s', JSON.stringify(resizeErr));
            });
          } catch (e) {
            hilog.warn(DOMAIN, 'hiwara', 'Set window decor failed: %{public}s', JSON.stringify(e));
          }
        });
      }
    });
  }

  onWindowStageDestroy(): void {
    hilog.info(DOMAIN, 'hiwara', '%{public}s', 'Ability onWindowStageDestroy');
  }

  onForeground(): void {
    hilog.info(DOMAIN, 'hiwara', '%{public}s', 'Ability onForeground');
  }

  onBackground(): void {
    hilog.info(DOMAIN, 'hiwara', '%{public}s', 'Ability onBackground');
  }
}
