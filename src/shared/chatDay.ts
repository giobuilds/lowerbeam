/**
 * The day a message was sent, for a model that otherwise only knows the days
 * it was trained on. Kept with the message as it was then, and never worked
 * out again: a line that changed later would make llama.cpp read everything
 * after it a second time. There is no clock time in it, for the same reason.
 */
export function chatDay(now = new Date(), zone = Intl.DateTimeFormat().resolvedOptions().timeZone): string {
  const day = new Intl.DateTimeFormat('en-GB', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric', timeZone: zone }).format(now)
  return `${day.replace(',', '')}, time zone ${zone}`
}
