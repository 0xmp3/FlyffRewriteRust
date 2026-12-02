// The pixels of `EarlyMessengerList` (v5 `CWndFriendCtrl::OnDraw`): hat at (2, 0), badge at (12, 10), channel digit at (21, 0), the name.

import { useSyncExternalStore } from 'react';
import { tintedSprite } from '../../controls/tint';
import { useSprite } from '../../controls/useSprite';
import { rectHeight, rectWidth } from '../../layout/geometry';
import { visibleRows } from '../../lists/geometry';
import { spriteRect } from '../../skin/atlas';
import { FONT, fontStyle } from '../../text/fonts';
import { cssColor } from '../../text/markup';
import type { WndEnv } from '../../wnd/env';
import { ControlHost } from '../../wnd/FrameWindowView';
import type { EarlyMessengerList } from './EarlyMessengerList';
import { MESSENGER_ICON_ATLAS, NAME_COLOR, parseSpriteRef, TEXT_DY } from './icons';

function Icon({
  env,
  icon,
  x,
  y,
  tint,
}: {
  env: WndEnv;
  icon: string | null | undefined;
  x: number;
  y: number;
  tint?: string | undefined;
}) {
  const index = parseSpriteRef(icon);
  const dto = index === null ? undefined : env.host.bundles.atlases?.atlases[MESSENGER_ICON_ATLAS];
  const sprite = useSprite(env, dto?.texture ?? null);
  const s = index === null ? undefined : dto?.sprites[index];
  if (!s || typeof sprite !== 'object') return null;
  const [sx, sy, w, h] = spriteRect(s, sprite.width, sprite.height);
  return (
    <div
      data-testid="messenger-icon"
      data-sprite={index}
      style={{
        position: 'absolute',
        left: x,
        top: y,
        width: w,
        height: h,
        backgroundImage: `url("${sprite.url}")`,
        backgroundSize: `${String(sprite.width)}px ${String(sprite.height)}px`,
        backgroundPosition: `${String(-sx)}px ${String(-sy)}px`,
        backgroundRepeat: 'no-repeat',
        pointerEvents: 'none',
        ...tintedSprite(tint, sprite, sx, sy),
      }}
    />
  );
}

export function EarlyMessengerListView({ control }: { control: EarlyMessengerList }) {
  const s = useSyncExternalStore(control.state.subscribe, control.state.get);
  const w = control.rectWindow;
  const c = control.rectClient;
  const [first, last] = visibleRows(s.scroll, s.page, s.rows.length, 0);
  const bar = control.scrollBar;
  return (
    <div
      className="ig"
      data-testid="messenger-list"
      style={{ width: rectWidth(w), height: rectHeight(w) }}
    >
      <div
        className="ig-client"
        style={{
          left: c.l - w.l,
          top: c.t - w.t,
          width: Math.max(0, rectWidth(c)),
          height: Math.max(0, rectHeight(c)),
          // a long text runs on over the scroll-bar column ("nOypax(Addict Mode)" of the stills)
          overflow: 'visible',
        }}
      >
        {s.rows.slice(first, last).map((row, i) => {
          const name = row.cells['name'];
          const selected = s.selection.includes(row.key);
          const color = selected ? NAME_COLOR.selected : (name?.color ?? NAME_COLOR.normal);
          return (
            <div
              key={row.key}
              data-testid="messenger-row"
              data-key={String(row.key)}
              data-selected={selected}
              style={{
                position: 'absolute',
                left: 0,
                top: control.rowsTop + i * control.geometry.pitch,
                width: rectWidth(c),
                height: control.geometry.pitch,
              }}
            >
              <Icon
                env={control.env}
                icon={row.cells['hat']?.icon}
                x={2}
                y={0}
                tint={row.cells['hat']?.text}
              />
              <Icon env={control.env} icon={row.cells['badge']?.icon} x={12} y={10} />
              <Icon env={control.env} icon={row.cells['channel']?.icon} x={21} y={0} />
              <div
                data-testid="messenger-text"
                style={{
                  position: 'absolute',
                  left: control.nameX,
                  top: TEXT_DY,
                  whiteSpace: 'pre',
                  color: cssColor(color),
                  pointerEvents: 'none',
                  ...fontStyle(FONT.text),
                }}
              >
                {name?.text ?? ''}
              </div>
            </div>
          );
        })}
      </div>
      {bar && <ControlHost control={bar} />}
    </div>
  );
}
