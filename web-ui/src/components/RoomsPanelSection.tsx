import React, { useEffect, useRef, useState } from 'react';
import {
  AlertTriangle,
  Eye,
  LayoutGrid,
  Pencil,
  Play,
  Scissors,
  Send,
  X,
} from 'lucide-react';
import { api } from '../api';
import { RoomScheduleSection } from './RoomScheduleSection';
import type {
  RobotStatus,
  Room,
  SplitLine,
  SplitRoomResponse,
  ToolMode,
} from '../types';

interface RoomsPanelSectionProps {
  rooms: Room[];
  mapSource?: string;
  snapshotTs?: number | null;
  status: RobotStatus | null;
  previewRoomId: number | null;
  onSelectPreviewRoom: (id: number | null) => void;
  onEditRoom: (room: Room) => void;
  onCleanRoomBbox: (room: Room) => Promise<void>;
  toolMode: ToolMode;
  onChangeToolMode: (m: ToolMode) => void;
  splitLine: SplitLine | null;
  onSetSplitLine: (line: SplitLine | null) => void;
  onRecordSplitPacket?: (label: string, pkt: { dp: number; base64: string; hex: string; bytes: number }) => void;
}

export const RoomsPanelSection: React.FC<RoomsPanelSectionProps> = ({
  rooms,
  mapSource,
  snapshotTs,
  status,
  previewRoomId,
  onSelectPreviewRoom,
  onEditRoom,
  onCleanRoomBbox,
  toolMode,
  onChangeToolMode,
  splitLine,
  onSetSplitLine,
  onRecordSplitPacket,
}) => {
  const isLiveMap = mapSource === 'local_hoslam_9999';
  const roomsById = new Map(rooms.map((r) => [r.id, r]));
  const selectedRoom = previewRoomId !== null ? roomsById.get(previewRoomId) ?? null : null;

  const selectedItemRef = useRef<HTMLDivElement | null>(null);

  // Keeps the selected row and its clean button on screen, also when the map made the selection.
  useEffect(() => {
    selectedItemRef.current?.scrollIntoView({ block: 'nearest', behavior: 'smooth' });
  }, [previewRoomId]);

  const [coordMode, setCoordMode] = useState<'pixel' | 'tuya'>('pixel');
  const [x1, setX1] = useState('60');
  const [y1, setY1] = useState('120');
  const [x2, setX2] = useState('220');
  const [y2, setY2] = useState('120');
  const [mergeA, setMergeA] = useState<number | null>(null);
  const [mergeB, setMergeB] = useState<number | null>(null);
  const [mergeResult, setMergeResult] = useState<SplitRoomResponse | null>(null);
  const [mergeError, setMergeError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [splitResult, setSplitResult] = useState<SplitRoomResponse | null>(null);
  const [splitError, setSplitError] = useState<string | null>(null);

  useEffect(() => {
    if (splitLine) {
      setCoordMode('pixel');
      setX1(String(Math.round(splitLine.x1)));
      setY1(String(Math.round(splitLine.y1)));
      setX2(String(Math.round(splitLine.x2)));
      setY2(String(Math.round(splitLine.y2)));
    }
  }, [splitLine]);

  const robotIdle =
    status?.online === true &&
    (status.fault_code ?? 0) === 0 &&
    status.power === false &&
    ['charging', 'charge_done', 'standby'].includes(status.status);

  useEffect(() => {
    setSplitResult(null);
    setSplitError(null);
    if (previewRoomId !== null) setMergeA(previewRoomId);
  }, [previewRoomId]);

  const roomName = (id: number) => `${roomsById.get(id)?.name ?? 'Cômodo'} (ID ${id})`;

  const runMerge = async (dryRun: boolean) => {
    setMergeError(null);
    setMergeResult(null);
    if (mergeA === null || mergeB === null || mergeA === mergeB) {
      setMergeError('Escolha dois cômodos diferentes e vizinhos.');
      return;
    }
    if (!dryRun && !window.confirm(`Unir ${roomName(mergeA)} e ${roomName(mergeB)} no robô real?`)) return;
    setBusy(true);
    try {
      const res = await api.mergeRooms({ room_a: mergeA, room_b: mergeB, dry_run: dryRun });
      setMergeResult(res);
      if (res.sent && res.packet) onRecordSplitPacket?.('Merge 0x32', res.packet);
    } catch (e) {
      setMergeError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const runSplit = async (dryRun: boolean) => {
    setSplitError(null);
    setSplitResult(null);
    if (!selectedRoom) {
      setSplitError('Selecione na lista o cômodo a dividir.');
      return;
    }
    const n1 = Number(x1);
    const n2 = Number(y1);
    const n3 = Number(x2);
    const n4 = Number(y2);
    if (![n1, n2, n3, n4].every((v) => Number.isFinite(v))) {
      setSplitError('Informe coordenadas numéricas válidas.');
      return;
    }
    if (!dryRun) {
      if (!robotIdle) {
        setSplitError('Robô precisa estar ocioso (charging/charge_done/standby), sem power e sem falha.');
        return;
      }
      if (!window.confirm(`Dividir ${roomName(selectedRoom.id)} no robô real?`)) {
        return;
      }
    }
    setBusy(true);
    try {
      const payload =
        coordMode === 'tuya'
          ? { tx1: Math.round(n1), ty1: Math.round(n2), tx2: Math.round(n3), ty2: Math.round(n4), room_id: selectedRoom.id, dry_run: dryRun }
          : { x1: n1, y1: n2, x2: n3, y2: n4, room_id: selectedRoom.id, dry_run: dryRun };
      const res = await api.splitRoom(payload);
      setSplitResult(res);
      // Show on the map the line that is really sent.
      if (res.extended && res.line_ok && res.line_px) onSetSplitLine(res.line_px);
      if (res.sent && res.packet) {
        onRecordSplitPacket?.(`Split 0x31 (cômodo ${selectedRoom.id})`, res.packet);
      }
    } catch (e) {
      setSplitError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="space-y-5">
      {/* Map Source Indicator */}
      <div
        className={`flex items-start gap-2 rounded-2xl px-3.5 py-2.5 text-[12px] leading-relaxed ${
          isLiveMap
            ? 'bg-[#30d158]/15 text-[#b7f5c6]'
            : 'bg-[#ff9f0a]/15 text-[#fde68a]'
        }`}
      >
        <LayoutGrid className="mt-0.5 h-3.5 w-3.5 shrink-0" />
        <div>
          {isLiveMap ? (
            <>
              <span className="font-semibold">Mapa ao vivo</span> (`local_hoslam_9999`). Selecione um cômodo para mandar o robô limpar só ele.
            </>
          ) : (
            <>
              <span className="font-semibold">Mapa salvo</span> (`{mapSource || 'local_cache'}`). Apenas visualização: você pode selecionar, renomear e recolorir cômodos, mas a limpeza de cômodo fica bloqueada até o mapa ao vivo estar disponível.
            </>
          )}
        </div>
      </div>

      {/* Tuya Rooms List */}
      <section className="space-y-2">
        <div className="flex items-center justify-between px-1">
          <h3 className="text-[12px] font-semibold uppercase tracking-wide text-[#c7c7cc]">
            Cômodos Tuya ({rooms.length})
          </h3>
          {selectedRoom && (
            <button
              onClick={() => onSelectPreviewRoom(null)}
              className="flex items-center gap-1 text-[11px] font-medium text-[#c7c7cc] hover:text-white"
            >
              <X className="h-3 w-3" /> Limpar prévia
            </button>
          )}
        </div>

        {rooms.length === 0 ? (
          <div className="ios-group px-4 py-3 text-[13px] text-[#c7c7cc]">
            Nenhum cômodo Tuya carregado no `lay.bin`.
          </div>
        ) : (
          <div className="ios-group divide-y divide-white/[0.06] overflow-hidden">
            {rooms.map((r) => {
              const isSel = previewRoomId === r.id;
              const overlaps = r.bbox_overlap_ids ?? [];
              return (
                <div key={r.id} ref={isSel ? selectedItemRef : undefined}>
                <div
                  onClick={() => onSelectPreviewRoom(isSel ? null : r.id)}
                  className={`flex cursor-pointer items-center gap-3 px-3.5 py-2.5 transition ${
                    isSel ? 'bg-[#0a84ff]/20' : 'hover:bg-white/[0.04]'
                  }`}
                >
                  <span
                    className="h-3.5 w-3.5 shrink-0 rounded-full ring-1 ring-white/30"
                    style={{ backgroundColor: r.color }}
                  />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-center gap-1.5">
                      <span className="truncate text-[13.5px] font-semibold text-white">{r.name}</span>
                      <span className="font-mono text-[10.5px] text-[#c7c7cc]">ID {r.id}</span>
                    </div>
                    <div className="flex items-center gap-2 text-[11.5px] text-[#c7c7cc]">
                      <span>{r.area_m2.toFixed(1)} m²</span>
                      {overlaps.length > 0 && (
                        <span className="flex items-center gap-0.5 text-[#fbbf24]">
                          <AlertTriangle className="h-3 w-3" /> bbox sobrepõe {overlaps.join(',')}
                        </span>
                      )}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={(e) => {
                      e.stopPropagation();
                      onEditRoom(r);
                    }}
                    title="Renomear / Recolorir"
                    className="flex h-7 w-7 items-center justify-center rounded-full bg-[#2c2c2e] text-[#e5e5ea] transition hover:bg-[#3a3a3c] hover:text-white"
                  >
                    <Pencil className="h-3.5 w-3.5" />
                  </button>
                </div>
                {isSel && (
                  <div className="bg-[#0a84ff]/20 px-3.5 pb-3">
                    <button
                      type="button"
                      disabled={!isLiveMap}
                      onClick={() => onCleanRoomBbox(r)}
                      className="flex w-full items-center justify-center gap-2 rounded-full bg-[#0a84ff] px-4 py-2.5 text-[13px] font-semibold text-white transition hover:bg-[#409cff] disabled:cursor-not-allowed disabled:bg-[#2c2c2e] disabled:text-[#8e8e93]"
                    >
                      <Play className="h-3.5 w-3.5 fill-current" />
                      {isLiveMap ? 'Limpar este cômodo' : 'Indisponível (mapa salvo)'}
                    </button>
                  </div>
                )}
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Experimental Room Split Tool (DP 105 / 0x31) */}
      <section className="space-y-2.5 border-t border-white/[0.08] pt-4">
        <div className="flex items-center justify-between px-1">
          <h3 className="flex items-center gap-1.5 text-[12px] font-semibold uppercase tracking-wide text-[#fbbf24]">
            <Scissors className="h-3.5 w-3.5" /> Divisão experimental (DP 105)
          </h3>
          <span className="rounded-full bg-[#ff9f0a]/20 px-2 py-0.5 font-mono text-[10px] font-semibold text-[#fde68a]">
            0x31
          </span>
        </div>

        <p className="px-1 text-[11.5px] leading-relaxed text-[#c7c7cc]">
          Desenhe a linha de corte no mapa ou informe coordenadas. A prévia não envia nada ao robô. Se enviado, o painel monitora <span className="font-mono text-white">DP 109</span> (Partition Error Status Prompt) e nunca altera o <span className="font-mono text-white">lay.bin</span> localmente.
        </p>

        <div className="flex gap-2">
          <button
            type="button"
            onClick={() => onChangeToolMode(toolMode === 'split' ? 'rooms' : 'split')}
            className={`flex flex-1 items-center justify-center gap-1.5 rounded-full px-3 py-2 text-[12.5px] font-semibold transition ${
              toolMode === 'split'
                ? 'bg-[#fbbf24] text-black'
                : 'bg-[#2c2c2e] text-white hover:bg-[#3a3a3c]'
            }`}
          >
            <Scissors className="h-3.5 w-3.5" />
            {toolMode === 'split' ? 'Desenhando corte…' : splitLine ? 'Redesenhar linha' : 'Desenhar linha'}
          </button>
          {splitLine && (
            <button
              type="button"
              onClick={() => {
                onSetSplitLine(null);
                setSplitResult(null);
              }}
              className="rounded-full bg-[#2c2c2e] px-3 py-2 text-[12px] font-medium text-[#c7c7cc] hover:bg-[#3a3a3c] hover:text-white"
            >
              Limpar
            </button>
          )}
        </div>

        <div className="ios-segmented grid grid-cols-2 gap-1">
          {(['pixel', 'tuya'] as const).map((m) => (
            <button
              key={m}
              type="button"
              onClick={() => setCoordMode(m)}
              className={`rounded-full py-1.5 text-[12px] font-semibold transition ${
                coordMode === m ? 'ios-segmented-active' : 'text-[#c7c7cc] hover:text-white'
              }`}
            >
              {m === 'pixel' ? 'Pixel (x,y)' : 'Tuya (tx,ty)'}
            </button>
          ))}
        </div>

        <div className="grid grid-cols-4 gap-1.5">
          {[
            { label: coordMode === 'tuya' ? 'tx1' : 'x1', val: x1, set: setX1 },
            { label: coordMode === 'tuya' ? 'ty1' : 'y1', val: y1, set: setY1 },
            { label: coordMode === 'tuya' ? 'tx2' : 'x2', val: x2, set: setX2 },
            { label: coordMode === 'tuya' ? 'ty2' : 'y2', val: y2, set: setY2 },
          ].map((f) => (
            <label key={f.label} className="space-y-1">
              <span className="block px-1 font-mono text-[10.5px] text-[#c7c7cc]">{f.label}</span>
              <input
                type="number"
                value={f.val}
                onChange={(e) => {
                  f.set(e.target.value);
                  if (coordMode === 'pixel') {
                    const next = { x1: Number(x1), y1: Number(y1), x2: Number(x2), y2: Number(y2), [f.label]: Number(e.target.value) };
                    if (Object.values(next).every((v) => Number.isFinite(v))) onSetSplitLine(next);
                  }
                }}
                className="ios26-input w-full px-2 py-1.5 font-mono text-[12px]"
              />
            </label>
          ))}
        </div>

        <div className="px-1 text-[12px] text-[#e5e5ea]">
          Cômodo a dividir:{' '}
          {selectedRoom ? (
            <span className="font-semibold text-white">{roomName(selectedRoom.id)}</span>
          ) : (
            <span className="text-[#fbbf24]">selecione na lista acima</span>
          )}
        </div>

        <div className="flex gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => runSplit(true)}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-full bg-[#2c2c2e] px-3 py-2 text-[12.5px] font-semibold text-white transition hover:bg-[#3a3a3c] disabled:opacity-50"
          >
            <Eye className="h-3.5 w-3.5" /> Prévia (dry-run)
          </button>
          <button
            type="button"
            disabled={busy || !robotIdle || !selectedRoom}
            title={robotIdle ? 'Enviar comando experimental ao robô' : 'Robô precisa estar ocioso (charging/charge_done/standby), sem power e sem falha'}
            onClick={() => runSplit(false)}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-full bg-[#ff9f0a] px-3 py-2 text-[12.5px] font-semibold text-black transition hover:bg-[#ffb340] disabled:cursor-not-allowed disabled:bg-[#2c2c2e] disabled:text-[#8e8e93]"
          >
            <Send className="h-3.5 w-3.5" /> Enviar ao robô
          </button>
        </div>

        {!robotIdle && (
          <div className="px-1 text-[11px] text-[#c7c7cc]">
            Envio real bloqueado: aguarde o robô ficar ocioso (<span className="font-mono">charging/charge_done/standby</span>, sem <span className="font-mono">power</span> e sem falha).
          </div>
        )}

        {splitError && (
          <div className="rounded-xl bg-[#3a1d1d] px-3 py-2 text-[12px] text-[#ffb4ab]">
            {splitError}
          </div>
        )}

        {splitResult && (
          <div
            className={`space-y-1.5 rounded-xl p-3 text-[11.5px] ${
              splitResult.dp109_error
                ? 'bg-[#3a1d1d] text-[#ffdada]'
                : splitResult.success
                ? 'bg-[#12351f] text-[#bbf7d0]'
                : splitResult.sent
                ? 'bg-[#3a2f12] text-[#fde68a]'
                : 'bg-[#1c1c1e] text-[#e5e5ea]'
            }`}
          >
            <div className="font-semibold">
              {splitResult.dp109_error
                ? `Robô recusou: DP 109 = ${splitResult.dp109_code}`
                : splitResult.success
                ? 'Divisão confirmada pelo robô'
                : splitResult.sent
                ? 'Enviado (divisão não confirmada)'
                : 'Prévia do pacote (não enviado)'}
            </div>
            <div className="font-mono text-[11px]">
              Tuya: ({splitResult.tx1}, {splitResult.ty1}) → ({splitResult.tx2}, {splitResult.ty2}) · cômodo {splitResult.room_id}
            </div>
            {splitResult.line_error && <div className="font-semibold text-[#ffb4ab]">{splitResult.line_error}</div>}
            {splitResult.line_ok && splitResult.extended && <div>Linha estendida até as paredes do cômodo.</div>}
            {splitResult.packet && (
              <>
                <div className="break-all font-mono text-[11px] text-[#7dd3fc]">
                  HEX ({splitResult.packet.bytes}B): {splitResult.packet.hex}
                </div>
                <div className="break-all font-mono text-[10.5px] text-[#c7c7cc]">
                  B64: {splitResult.packet.base64}
                </div>
              </>
            )}
            {splitResult.dp109_values && splitResult.dp109_values.length > 0 && (
              <div className="font-mono text-[10.5px]">
                DP 109 observado: {JSON.stringify(splitResult.dp109_values)}
              </div>
            )}
            {splitResult.message && <div className="leading-relaxed opacity-90">{splitResult.message}</div>}
          </div>
        )}
      </section>

      {/* Room Merge (DP 105 / 0x32) */}
      <section className="space-y-2.5 border-t border-white/[0.08] pt-4">
        <h3 className="px-1 text-[12px] font-semibold uppercase tracking-wide text-[#fbbf24]">
          Unir cômodos (experimental, 0x32)
        </h3>
        <div className="grid grid-cols-2 gap-1.5">
          {([[mergeA, setMergeA], [mergeB, setMergeB]] as const).map(([value, set], i) => (
            <select
              key={i}
              aria-label={`Cômodo ${i + 1} da união`}
              value={value ?? ''}
              onChange={(e) => {
                set(e.target.value === '' ? null : Number(e.target.value));
                setMergeResult(null);
                setMergeError(null);
              }}
              className="ios26-input w-full px-2 py-1.5 text-[12px]"
            >
              <option value="">Escolha…</option>
              {rooms.map((r) => (
                <option key={r.id} value={r.id}>{r.name} (ID {r.id})</option>
              ))}
            </select>
          ))}
        </div>
        <div className="flex gap-2">
          <button
            type="button"
            disabled={busy}
            onClick={() => runMerge(true)}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-full bg-[#2c2c2e] px-3 py-2 text-[12.5px] font-semibold text-white transition hover:bg-[#3a3a3c] disabled:opacity-50"
          >
            <Eye className="h-3.5 w-3.5" /> Prévia (dry-run)
          </button>
          <button
            type="button"
            disabled={busy || !robotIdle}
            onClick={() => runMerge(false)}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-full bg-[#ff9f0a] px-3 py-2 text-[12.5px] font-semibold text-black transition hover:bg-[#ffb340] disabled:cursor-not-allowed disabled:bg-[#2c2c2e] disabled:text-[#8e8e93]"
          >
            <Send className="h-3.5 w-3.5" /> Unir no robô
          </button>
        </div>
        {mergeError && (
          <div className="rounded-xl bg-[#3a1d1d] px-3 py-2 text-[12px] text-[#ffb4ab]">{mergeError}</div>
        )}
        {mergeResult && (
          <div className={`space-y-1.5 rounded-xl p-3 text-[11.5px] ${mergeResult.dp109_error ? 'bg-[#3a1d1d] text-[#ffdada]' : 'bg-[#1c1c1e] text-[#e5e5ea]'}`}>
            {mergeResult.packet && (
              <div className="break-all font-mono text-[11px] text-[#7dd3fc]">HEX: {mergeResult.packet.hex}</div>
            )}
            <div className="leading-relaxed">{mergeResult.message}</div>
          </div>
        )}
      </section>

      <RoomScheduleSection rooms={rooms} />

      {snapshotTs && (
        <p className="px-1 text-[11px] leading-relaxed text-[#c7c7cc]">
          Cômodos do mapa salvo em {new Date(snapshotTs * 1000).toLocaleString('pt-BR')}. Edições feitas no robô só aparecem aqui depois que um novo lay.bin for baixado.
        </p>
      )}
    </div>
  );
};
