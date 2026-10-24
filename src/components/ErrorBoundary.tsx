import { Component, ReactNode } from 'react';
import { AlertTriangle, RefreshCw } from 'lucide-react';
import { Button } from '@/components/ui/button';

interface Props {
    children: ReactNode;
}

interface State {
    hasError: boolean;
    error: Error | null;
}

export class ErrorBoundary extends Component<Props, State> {
    constructor(props: Props) {
        super(props);
        this.state = { hasError: false, error: null };
    }

    static getDerivedStateFromError(error: Error): State {
        return { hasError: true, error };
    }

    handleReset = () => {
        this.setState({ hasError: false, error: null });
        window.location.reload();
    };

    render() {
        if (this.state.hasError) {
            return (
                <div className="flex flex-col items-center justify-center min-h-screen bg-background p-8">
                    <div className="flex flex-col items-center gap-6 max-w-md text-center">
                        <div className="h-16 w-16 rounded-full bg-destructive/10 flex items-center justify-center">
                            <AlertTriangle className="h-8 w-8 text-destructive" />
                        </div>
                        <div className="space-y-2">
                            <h1 className="text-2xl font-bold text-foreground">
                                Something went wrong
                            </h1>
                            <p className="text-muted-foreground">
                                An unexpected error occurred. Please try refreshing the application.
                            </p>
                        </div>
                        {this.state.error && (
                            <pre className="text-xs text-left bg-secondary/50 p-4 rounded-lg overflow-auto max-w-full max-h-32 text-muted-foreground">
                                {this.state.error.message}
                            </pre>
                        )}
                        <Button onClick={this.handleReset} className="gap-2">
                            <RefreshCw className="h-4 w-4" />
                            Refresh Application
                        </Button>
                    </div>
                </div>
            );
        }

        return this.props.children;
    }
}
