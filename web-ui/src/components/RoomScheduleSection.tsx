import React, { useCallback, useEffect, useState } from 'react';
import { AlertTriangle, CalendarClock, Plus, Trash2 } from 'lucide-react';
import { api } from '../api';
import type { Room, RoomSchedule } from '../types';

const DAY_LABELS = ['Dom', 'Seg', 'Ter', 'Qua', 'Qui', 'Sex', 'Sáb'];
const ALL_DAYS = [0, 1, 2, 3, 4, 5, 6];

interface RoomScheduleSectionProps {
  rooms: Room[];
}

export const RoomScheduleSection: React.FC<RoomScheduleSectionProps> = ({ rooms }) => {
  const [schedules, setSchedules] = useState<RoomSchedule[]>([]);
  const [serverTime, setServerTime] = useState<string>('');
  const [timezone, setTimezone] = useState<string>('');
  const [loading, setLoading] = useState<boolean>(true);
  const [busy, setBusy] = useState<boolean>(false);
  const [error, setError] = useState<string | null>(null);

  const [roomId, setRoomId] = useState<number | ''>('');
  const [time, setTime] = useState<string>('22:00');
  const [days, setDays] = useState<number[]>(ALL_DAYS);
  const [name, setName] = useState<string>('');

  const roomsById = new Map(rooms.map((r) => [r.id, r]));

  const load = useCallback(async () => {
    try {
      const data = await api.getSchedules();
      setSchedules(data.schedules);
      setServerTime(data.server_time);
      setTimezone(data.timezone);
      setError(null);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  useEffect(() => {
    if (roomId === '' && rooms.length > 0) {
      setRoomId(rooms[0].id);
    }
  }, [rooms, roomId]);

  const toggleDay = (d: number) => {
    setDays((prev) =>
      prev.includes(d) ? prev.filter((x) => x !== d) : [...prev, d].sort((a, b) => a - b),
    );
  };

  const handleCreate = async (e: React.FormEvent) => {
    e.preventDefault();
    setError(null);
    if (roomId === '') {
      setError('Escolha um cômodo do mapa atual.');
      return;
    }
    if (days.length === 0) {
      setError('Selecione pelo menos um dia da semana.');
      return;
    }
    setBusy(true);
    try {
      const res = await api.createSchedule({
        name: name.trim() || undefined,
        room_ids: [roomId],
        time,
        days,
        passes: 1,
        enabled: true,
      });
      setSchedules((prev) => [...prev, res.schedule]);
      setName('');
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleToggle = async (s: RoomSchedule) => {
    setError(null);
    setBusy(true);
    try {
      const res = await api.updateSchedule(s.id, { enabled: !s.enabled });
      setSchedules((prev) => prev.map((x) => (x.id === s.id ? res.schedule : x)));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleDelete = async (s: RoomSchedule) => {
    setError(null);
    setBusy(true);
    try {
      await api.deleteSchedule(s.id);
      setSchedules((prev) => prev.filter((x) => x.id !== s.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const formatDays = (ds: number[]) =>
    ds.length === 7 ? 'Todos os dias' : ds.map((d) => DAY_LABELS[d] ?? String(d)).join(', ');

  return (
    <section className="space-y-2.5 border-t border-white/[0.08] pt-4">
      <div className="flex items-center justify-between px-1">
        <h3 className="flex items-center gap-1.5 text-[12px] font-semibold uppercase tracking-wide text-[#30d158]">
          <CalendarClock className="h-3.5 w-3.5" /> Agendamento
        </h3>
        {serverTime && (
          <span className="font-mono text-[10px] text-[#8e8e93]" title={timezone}>
            {serverTime.slice(11, 16)}
          </span>
        )}
      </div>

      <form onSubmit={handleCreate} className="space-y-2 rounded-xl bg-[#1c1c1e] p-2.5">
        <div className="grid grid-cols-[1fr_auto] gap-1.5">
          <select
            aria-label="Cômodo do agendamento"
            value={roomId}
            onChange={(e) => setRoomId(e.target.value === '' ? '' : Number(e.target.value))}
            className="ios26-input w-full px-2 py-1.5 text-[12px]"
          >
            {rooms.length === 0 ? (
              <option value="">Sem cômodos no mapa</option>
            ) : (
              rooms.map((r) => (
                <option key={r.id} value={r.id}>
                  {r.name} ({r.area_m2.toFixed(1)} m²)
                </option>
              ))
            )}
          </select>
          <input
            aria-label="Horário do agendamento"
            type="time"
            required
            value={time}
            onChange={(e) => setTime(e.target.value)}
            className="ios26-input px-2 py-1.5 font-mono text-[12px]"
          />
        </div>

        <input
          aria-label="Nome do agendamento"
          type="text"
          placeholder="Nome opcional (ex.: Limpeza noturna sala)"
          value={name}
          onChange={(e) => setName(e.target.value)}
          className="ios26-input w-full px-2 py-1.5 text-[12px]"
        />

        <div className="flex flex-wrap gap-1">
          {DAY_LABELS.map((label, idx) => {
            const active = days.includes(idx);
            return (
              <button
                key={label}
                type="button"
                onClick={() => toggleDay(idx)}
                className={`rounded-md px-1.5 py-1 text-[10.5px] font-semibold transition ${
                  active
                    ? 'bg-[#30d158]/25 text-[#bbf7d0] ring-1 ring-[#30d158]/60'
                    : 'bg-[#2c2c2e] text-[#8e8e93] hover:text-white'
                }`}
              >
                {label}
              </button>
            );
          })}
        </div>

        <button
          type="submit"
          disabled={busy || rooms.length === 0 || days.length === 0}
          className="flex w-full items-center justify-center gap-1.5 rounded-full bg-[#30d158] px-3 py-1.5 text-[12px] font-semibold text-black transition hover:bg-[#4ade80] disabled:cursor-not-allowed disabled:bg-[#2c2c2e] disabled:text-[#8e8e93]"
        >
          <Plus className="h-3.5 w-3.5" /> Adicionar agendamento
        </button>
      </form>

      {error && (
        <div className="rounded-xl bg-[#3a1d1d] px-3 py-2 text-[11.5px] text-[#ffb4ab]">{error}</div>
      )}

      {loading ? (
        <p className="px-1 text-[11.5px] text-[#8e8e93]">Carregando agendamentos…</p>
      ) : schedules.length === 0 ? (
        <p className="px-1 text-[11.5px] text-[#8e8e93]">Nenhum agendamento cadastrado.</p>
      ) : (
        <div className="space-y-1.5">
          {schedules.map((s) => {
            const missingIds = s.room_ids.filter((id) => !roomsById.has(id));
            const roomLabels = s.room_ids
              .map((id) => roomsById.get(id)?.name ?? `ID ${id}`)
              .join(', ');
            return (
              <div key={s.id} className="space-y-1.5 rounded-xl bg-[#1c1c1e] p-2.5 text-[11.5px]">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="truncate font-semibold text-white">
                      {s.name || roomLabels}
                    </div>
                    <div className="text-[11px] text-[#c7c7cc]">
                      <span className="font-mono text-[#e5e5ea]">{s.time}</span> · {formatDays(s.days)}
                    </div>
                    {s.name && (
                      <div className="truncate text-[10.5px] text-[#8e8e93]">Cômodo: {roomLabels}</div>
                    )}
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <button
                      type="button"
                      disabled={busy}
                      onClick={() => void handleToggle(s)}
                      className={`rounded-full px-2 py-0.5 text-[10.5px] font-semibold transition ${
                        s.enabled
                          ? 'bg-[#30d158]/20 text-[#bbf7d0] ring-1 ring-[#30d158]/50'
                          : 'bg-[#2c2c2e] text-[#8e8e93]'
                      }`}
                    >
                      {s.enabled ? 'Ativo' : 'Pausado'}
                    </button>
                    <button
                      type="button"
                      aria-label={`Remover agendamento ${s.name || roomLabels}`}
                      disabled={busy}
                      onClick={() => void handleDelete(s)}
                      className="rounded-full p-1 text-[#8e8e93] transition hover:bg-[#3a1d1d] hover:text-[#ffb4ab]"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                    </button>
                  </div>
                </div>

                {missingIds.length > 0 && (
                  <div className="flex items-start gap-1.5 rounded-lg bg-[#3a2f12] px-2 py-1.5 text-[10.5px] text-[#fde68a]">
                    <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                    <span>
                      Cômodo ID {missingIds.join(', ')} não existe mais no mapa atual (pode ter mudado após divisão/união).
                    </span>
                  </div>
                )}

                {s.last_run_at && (
                  <div className="text-[10.5px] text-[#8e8e93]">
                    Última: {s.last_run_at} — <span className="text-[#c7c7cc]">{s.last_result ?? '—'}</span>
                  </div>
                )}
              </div>
            );
          })}
        </div>
      )}
    </section>
  );
};
