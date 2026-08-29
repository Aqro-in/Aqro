/** @type {import('tailwindcss').Config} */
export default {
  content: [
    "./index.html",
    "./src/**/*.{js,ts,jsx,tsx}",
  ],
  darkMode: 'class',
  theme: {
    extend: {
      colors: {
        bg: {
          base: '#090a0f',
          surface: '#0f1117',
          card: '#141721',
          hover: '#1a1e2b',
          elevated: '#202534',
        },
        border: {
          subtle: 'rgba(255, 255, 255, 0.06)',
          muted: 'rgba(255, 255, 255, 0.12)',
          accent: 'rgba(56, 189, 248, 0.4)',
        },
        accent: {
          cyan: '#38bdf8',
          blue: '#60a5fa',
          violet: '#a78bfa',
          emerald: '#34d399',
          amber: '#fbbf24',
          rose: '#fb7185',
        },
        fg: {
          primary: '#f8fafc',
          secondary: '#94a3b8',
          muted: '#64748b',
          dim: '#475569',
        }
      },
      fontFamily: {
        mono: ['"JetBrains Mono"', '"Fira Code"', '"Cascadia Code"', 'Consolas', 'monospace'],
        sans: ['"Inter"', 'system-ui', '-apple-system', 'BlinkMacSystemFont', 'sans-serif'],
      },
      boxShadow: {
        'glow-subtle': '0 0 20px -5px rgba(56, 189, 248, 0.15)',
        'pane-active': '0 0 0 1px #38bdf8, 0 8px 24px -6px rgba(0, 0, 0, 0.6)',
        'pane-inactive': '0 0 0 1px rgba(255, 255, 255, 0.06)',
        'modal': '0 24px 48px -12px rgba(0, 0, 0, 0.8), 0 0 0 1px rgba(255, 255, 255, 0.08)',
      },
      animation: {
        'fade-in': 'fadeIn 0.12s cubic-bezier(0.16, 1, 0.3, 1)',
        'slide-up': 'slideUp 0.15s cubic-bezier(0.16, 1, 0.3, 1)',
        'slide-left': 'slideLeft 0.2s cubic-bezier(0.16, 1, 0.3, 1)',
      },
      keyframes: {
        fadeIn: {
          '0%': { opacity: '0' },
          '100%': { opacity: '1' },
        },
        slideUp: {
          '0%': { opacity: '0', transform: 'translateY(6px) scale(0.99)' },
          '100%': { opacity: '1', transform: 'translateY(0) scale(1)' },
        },
        slideLeft: {
          '0%': { transform: 'translateX(100%)' },
          '100%': { transform: 'translateX(0)' },
        }
      }
    },
  },
  plugins: [],
}
