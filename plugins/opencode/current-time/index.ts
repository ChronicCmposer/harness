export type TimeResult = {
  iso: string
  epoch_ms: number
  timezone: string
  utc_offset: string
  weekday: string
}

export type TimeError = {
  error: "invalid_timezone"
  timezone: string
}

const WEEKDAY_FORMAT: Intl.DateTimeFormatOptions = { weekday: "long" }

function pad(value: number, width = 2): string {
  return String(value).padStart(width, "0")
}

function formatOffset(offsetMinutes: number): string {
  const sign = offsetMinutes < 0 ? "-" : "+"
  const absolute = Math.abs(offsetMinutes)
  return `${sign}${pad(Math.floor(absolute / 60))}:${pad(absolute % 60)}`
}

// Offset of `timeZone` from UTC at the instant `date`, in minutes.
// Compares the zone's wall-clock reading against the instant itself; whole
// minutes because RFC 3339 offsets are expressed as ±HH:MM.
function offsetMinutesAt(date: Date, timeZone: string): number {
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  }).formatToParts(date)

  const field = (type: string) =>
    Number(parts.find((part) => part.type === type)?.value)

  const wallClockMs = Date.UTC(
    field("year"),
    field("month") - 1,
    field("day"),
    field("hour"),
    field("minute"),
    field("second"),
  )
  const instantMs = Math.floor(date.getTime() / 1000) * 1000
  return Math.round((wallClockMs - instantMs) / 60_000)
}

function render(
  date: Date,
  timeZone: string | undefined,
  timezoneLabel: string,
  offsetMinutes: number,
): TimeResult {
  const shifted = new Date(date.getTime() + offsetMinutes * 60_000)
  const utcOffset = formatOffset(offsetMinutes)
  const iso =
    `${shifted.getUTCFullYear()}-${pad(shifted.getUTCMonth() + 1)}-${pad(shifted.getUTCDate())}` +
    `T${pad(shifted.getUTCHours())}:${pad(shifted.getUTCMinutes())}:${pad(shifted.getUTCSeconds())}` +
    utcOffset

  const weekday = new Intl.DateTimeFormat("en-US", {
    ...WEEKDAY_FORMAT,
    ...(timeZone === undefined ? {} : { timeZone }),
  }).format(date)

  return {
    iso,
    epoch_ms: date.getTime(),
    timezone: timezoneLabel,
    utc_offset: utcOffset,
    weekday,
  }
}

export function formatNow(date: Date, tz?: string): TimeResult | TimeError {
  if (tz !== undefined) {
    try {
      return render(date, tz, tz, offsetMinutesAt(date, tz))
    } catch {
      return { error: "invalid_timezone", timezone: tz }
    }
  }

  const resolved = Intl.DateTimeFormat().resolvedOptions().timeZone
  if (resolved) {
    try {
      return render(date, resolved, resolved, offsetMinutesAt(date, resolved))
    } catch {
      // Unresolvable resolved zone: fall through to Date-derived local offset.
    }
  }

  return render(date, undefined, "local", -date.getTimezoneOffset())
}

export default {
  id: "current-time",
  async setup(ctx) {
    await ctx.tool.transform((editor) =>
      editor.add({
        name: "current_time",
        description:
          "Return the current system date and time with timezone offset. Use this whenever you need the present moment instead of guessing.",
        input: {
          type: "object",
          properties: {},
          additionalProperties: false,
        },
        async execute() {
          return { content: JSON.stringify(formatNow(new Date())) }
        },
      }),
    )
  },
}
