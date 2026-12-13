import dayjs from 'dayjs';

export function nowLocal(): string {
    return dayjs().format('YYYY-MM-DD HH:mm:ssZ');
}
