# Интерфейс landscapethat! — UX1

Три полноценных рабочих пространства используют один документ и общие команды. Не имитируем оформление macOS; перенимаем ясную иерархию, работу из контекста, доступность клавиатуры и приоритет проекта над хромом.

- Верхняя строка: название проекта, признак несохранённых правок, переключатель пространства, открыть/отменить/вернуть/поиск/сохранить. F1–F3 и Ctrl/Cmd+K.
- Контекстные инструменты не уменьшаются до нечитаемых размеров: при узком окне переходят на вторую строку.
- Инспектор зависит от рабочего пространства, объекта или активного инструмента. Скрытие возвращает площадь холста, открытие восстанавливает панель. Вертикальная прокрутка вычисляется по фактической высоте текущих элементов, а не по условному максимуму.
- Палитра команд — модальный поиск русских названий по активному контексту. Стрелки, Enter и Esc; недоступные строки не исполняются.
- Тёмные нейтральные поверхности, мягкая белая типографика, читаемое выделение текущих инструментов. Белая заливка только для важных действий принятия/сохранения; сцена сохраняет натуральные цвета.
- Статический Inter 4.1 Regular / Medium / SemiBold, SIL OFL 1.1; см. `assets/fonts/inter/README.md`. Не используем SF Pro или SF Symbols.

Референсы:
- [Apple — Designing for macOS](https://developer.apple.com/design/human-interface-guidelines/designing-for-macos)
- [Apple — Toolbars](https://developer.apple.com/design/human-interface-guidelines/toolbars)
- [Apple — Typography](https://developer.apple.com/design/human-interface-guidelines/typography)
- [Apple — Focus and selection](https://developer.apple.com/design/human-interface-guidelines/focus-and-selection)
- [Twinmotion — Properties](https://dev.epicgames.com/documentation/twinmotion/the-properties-panel-in-twinmotion)
- [SketchUp — Search](https://help.sketchup.com/en/sketchup/search-tools-commands-and-extensions)
- [Shapr3D — Adaptive user interface](https://support.shapr3d.com/hc/en-us/articles/7873882619548-Adaptive-user-interface) и [Command Search](https://support.shapr3d.com/hc/en-us/articles/7873942926876-Command-Search): поиск использует реальные команды активного контекста, не отдельную демонстрационную систему.
- [Vectorworks — Palettes and tool sets](https://app-help.vectorworks.net/2027/eng/VW2027_Guide/Start/Palettes_and_tool_sets.htm): инструменты и свойства сгруппированы по рабочей задаче; сохраняем состояние выбора и вид сцены при изменении панели.
- [Blender — Areas](https://docs.blender.org/manual/en/latest/interface/window_system/areas.html): приоритет холста, скрытие/возврат инспектора без изменения модели.
- [Grasshopper — Component search](https://developer.rhino3d.com/api/grasshopper/html/M_Grasshopper_GUI_Canvas_GH_Canvas_ShowComponentSearchBox.htm): поиск узлов и переход к их фактическим параметрам.
- [Inter](https://rsms.me/inter/) — открытая типографика; [Lucide license](https://lucide.dev/license) — референс для будущего простого векторного набора, сторонние иконки не входят в данный срез.
- [Bevy 0.20 — headless widgets](https://bevy.org/news/bevy-0-20/)
- [Bevy Feathers gallery](https://bevy.org/examples/ui-user-interface/feathers-gallery/)

В текущем срезе нет заявления об ускорении FPS или времени построения дерева виджетов: нативные сценарии проверяются на реальном UI, программный Vulkan/llvmpipe не заменяет аппаратный тест. Скрытие панели сохраняет мировую точку центра, переключатель пространства не переписывает общий проект, а модальная палитра не передаёт щелчки подлежащему холсту.

Следующие отдельные шаги: retained-виджеты для наведения и фокуса без полного перестроения дерева; более компактные контекстные формы и раскрывающиеся разделы в каталоге/покрытиях; оригинальный векторный иконографический набор; реальная клавиатурная навигация между всеми контролами и проверка доступности. Не обещаем системные функции macOS, которых в текущем кроссплатформенном UI нет.
