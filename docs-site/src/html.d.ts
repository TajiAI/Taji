import 'react';

declare module 'react' {
  interface ButtonHTMLAttributes<T> {
    command?: string;
    commandFor?: string;
  }
  interface HTMLAttributes<T> {
    focusgroup?: string;
  }
}
